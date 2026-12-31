//! Leaderboards through the generated GraphQL surface: role-structured roots,
//! viewer-bound `myRank`, `@live` top-N driven by the projector's change
//! listener, the client manifest section and the static SDL, all through the
//! engine's external read source extension point.

#![cfg(feature = "graphql")]

use distributed::graphql::IdentityConfig;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use async_graphql::Request;
use distributed::domain_event::{DomainEventOccurrence, ExternalEventSource};
use distributed::graphql::graphql_sdl_from_surface;
use distributed::graphql::GraphqlEngine;
use distributed::graphql::{
    build_surface, surface_for_role, ExternalReadSource, SurfaceDialect, SurfaceOptions,
};
use distributed::graphql::{DistributedClientManifest, DistributedClientSurfaceExport};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed_leaderboard::{
    Board, ClientLeaderboard, InMemoryLeaderboard, LeaderboardChange, LeaderboardError,
    LeaderboardGrant, LeaderboardProjector, LeaderboardRoots, LeaderboardStore, LeaderboardSurface,
    ScorePolicy, ScoreSubmission, LEADERBOARDS_SECTION,
};
use futures_util::StreamExt;

fn xp_board() -> Board {
    Board::high_first("mobpit.xp").unwrap()
}

fn xp_surface() -> LeaderboardSurface {
    LeaderboardSurface::single("xp", &xp_board())
        .limits(3, 5, 2)
        .grant("user", LeaderboardGrant::read())
        .grant("moderator", LeaderboardGrant::read().rank_any_member())
}

fn season_surface() -> LeaderboardSurface {
    LeaderboardSurface::family(
        "season",
        "season.xp",
        distributed_leaderboard::ScoreOrder::HighFirst,
    )
    .grant("user", LeaderboardGrant::top_only())
}

async fn engine(store: Arc<InMemoryLeaderboard>) -> GraphqlEngine {
    let repo = distributed::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    let catalog = distributed::table::ReadModelCatalog::new("leaderboards");
    GraphqlEngine::from_schema_catalog(&catalog, repo.pool().clone())
        .unwrap()
        .identity(IdentityConfig::dev_headers())
        .roles(&["user", "moderator"])
        .external_read_source(Arc::new(LeaderboardRoots::new(xp_surface(), store.clone())))
        .external_read_source(Arc::new(LeaderboardRoots::new(season_surface(), store)))
        .build()
        .expect("build engine")
}

fn session(role: &str, user: Option<&str>) -> Session {
    let mut session = Session::new();
    session.set(ROLE_KEY, role);
    if let Some(user) = user {
        session.set(USER_ID_KEY, user);
    }
    session
}

async fn seed(store: &InMemoryLeaderboard) {
    for (member, score) in [("ann", 50.0), ("bob", 40.0), ("cat", 30.0), ("dan", 20.0)] {
        store
            .submit(
                &xp_board(),
                &ScoreSubmission::new(member, score, ScorePolicy::Replace),
            )
            .await
            .unwrap();
    }
}

async fn run(engine: &GraphqlEngine, session: &Session, query: &str) -> serde_json::Value {
    let response = engine.execute(session, Request::new(query)).await;
    serde_json::to_value(&response).unwrap()
}

fn error_code(response: &serde_json::Value) -> Option<&str> {
    response["errors"][0]["extensions"]["code"].as_str()
}

#[tokio::test]
async fn top_around_and_my_rank_read_the_board_for_the_viewer() {
    let store = Arc::new(InMemoryLeaderboard::new());
    seed(&store).await;
    let engine = engine(store).await;
    let cat = session("user", Some("cat"));

    let top = run(&engine, &cat, "{ xpLeaderboard { rank member score } }").await;
    assert_eq!(
        top["data"]["xpLeaderboard"],
        serde_json::json!([
            { "rank": 0, "member": "ann", "score": 50.0 },
            { "rank": 1, "member": "bob", "score": 40.0 },
            { "rank": 2, "member": "cat", "score": 30.0 },
        ]),
        "default first = 3"
    );
    let around = run(
        &engine,
        &cat,
        "{ xpLeaderboardAround(radius: 1) { member } }",
    )
    .await;
    assert_eq!(
        around["data"]["xpLeaderboardAround"],
        serde_json::json!([{ "member": "bob" }, { "member": "cat" }, { "member": "dan" }])
    );
    let mine = run(&engine, &cat, "{ xpMyRank { rank member score } }").await;
    assert_eq!(
        mine["data"]["xpMyRank"],
        serde_json::json!({ "rank": 2, "member": "cat", "score": 30.0 })
    );
    let unranked = run(
        &engine,
        &session("user", Some("zed")),
        "{ xpMyRank { rank } }",
    )
    .await;
    assert_eq!(unranked["data"]["xpMyRank"], serde_json::Value::Null);

    let season = run(
        &engine,
        &cat,
        r#"{ seasonLeaderboard(board: "s1") { member } }"#,
    )
    .await;
    assert_eq!(season["data"]["seasonLeaderboard"], serde_json::json!([]));
}

#[tokio::test]
async fn my_rank_is_bound_to_the_session_and_ranking_others_needs_the_grant() {
    let store = Arc::new(InMemoryLeaderboard::new());
    seed(&store).await;
    let engine = engine(store).await;
    let cat = session("user", Some("cat"));

    // A user cannot name another member: no argument, no `xpRank` root.
    let spoofed = run(&engine, &cat, r#"{ xpMyRank(member: "ann") { rank } }"#).await;
    assert!(spoofed["errors"].is_array(), "{spoofed}");
    let other = run(&engine, &cat, r#"{ xpRank(member: "ann") { rank } }"#).await;
    assert!(other["errors"].is_array(), "{other}");
    // Around-me is the viewer's neighbourhood only.
    let around = run(
        &engine,
        &cat,
        r#"{ xpLeaderboardAround(member: "ann") { rank } }"#,
    )
    .await;
    assert!(around["errors"].is_array(), "{around}");

    // A moderator granted `rank_any_member` may rank anyone.
    let moderator = session("moderator", Some("mod-1"));
    let ranked = run(
        &engine,
        &moderator,
        r#"{ xpRank(member: "ann") { rank score } }"#,
    )
    .await;
    assert_eq!(
        ranked["data"]["xpRank"],
        serde_json::json!({ "rank": 0, "score": 50.0 })
    );

    // Without the member claim the viewer-relative roots fail closed.
    let anonymous = run(&engine, &session("user", None), "{ xpMyRank { rank } }").await;
    assert_eq!(error_code(&anonymous), Some("FORBIDDEN"), "{anonymous}");
}

#[tokio::test]
async fn arguments_are_validated() {
    let store = Arc::new(InMemoryLeaderboard::new());
    let engine = engine(store).await;
    let cat = session("user", Some("cat"));
    for query in [
        "{ xpLeaderboard(first: 6) { rank } }",
        "{ xpLeaderboard(first: 0) { rank } }",
        "{ xpLeaderboardAround(radius: 3) { rank } }",
        r#"{ seasonLeaderboard(board: "not a key") { rank } }"#,
    ] {
        let response = run(&engine, &cat, query).await;
        assert_eq!(
            error_code(&response),
            Some("BAD_REQUEST"),
            "{query}: {response}"
        );
    }
    let missing = run(&engine, &cat, "{ seasonLeaderboard { rank } }").await;
    assert!(
        missing["errors"].is_array(),
        "family boards require `board`"
    );
}

#[derive(serde::Serialize, serde::Deserialize, distributed::domain_event::DomainEvent)]
#[domain_event(name = "test.xp_gained", version = 1)]
struct XpGained {
    player: String,
    xp: u32,
}

fn gained(position: u64, player: &str, xp: u32) -> DomainEventOccurrence {
    DomainEventOccurrence::capture_external(
        ExternalEventSource {
            producer: "zone.sim".into(),
            stream: "zone-1".into(),
            position,
            key: "xp".into(),
            variant: None,
        },
        UNIX_EPOCH + Duration::from_millis(position),
        Default::default(),
        &XpGained {
            player: player.into(),
            xp,
        },
    )
    .unwrap()
}

fn xp_changes(event: &DomainEventOccurrence) -> Result<Vec<LeaderboardChange>, LeaderboardError> {
    let body: XpGained = event
        .decode_body()
        .map_err(|error| LeaderboardError::invalid(error.to_string()))?;
    Ok(vec![LeaderboardChange::new(
        xp_board(),
        ScoreSubmission::new(body.player, f64::from(body.xp), ScorePolicy::Increment),
    )])
}

#[tokio::test]
async fn live_top_n_updates_after_an_applied_score_change() {
    let store = Arc::new(InMemoryLeaderboard::new());
    seed(&store).await;
    let engine = engine(store.clone()).await;
    let projector = LeaderboardProjector::new(store.clone(), Arc::new(xp_changes))
        .with_change_listener(distributed_leaderboard::change_listener(&engine));

    let mut stream = engine.execute_stream(
        &session("user", Some("dan")),
        Request::new("subscription { xpLeaderboard(first: 2) { member score } }"),
    );
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&first.data).unwrap()["xpLeaderboard"],
        serde_json::json!([{ "member": "ann", "score": 50.0 }, { "member": "bob", "score": 40.0 }])
    );

    // A change below the top two re-executes but does not push (hash gate).
    projector.apply_event(&gained(1, "dan", 5)).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(400), stream.next())
            .await
            .is_err(),
        "no push when the top-N is unchanged"
    );

    projector.apply_event(&gained(2, "dan", 100)).await.unwrap();
    let pushed = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&pushed.data).unwrap()["xpLeaderboard"],
        serde_json::json!([{ "member": "dan", "score": 125.0 }, { "member": "ann", "score": 50.0 }])
    );

    // A redelivered (duplicate) event changes nothing and pushes nothing.
    projector.apply_event(&gained(2, "dan", 100)).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(400), stream.next())
            .await
            .is_err()
    );
}

fn surfaces() -> distributed::graphql::Surface {
    let options = SurfaceOptions {
        dialect: SurfaceDialect::Sqlite,
        aggregates: false,
        subscriptions: true,
        default_limit: 100,
        max_limit: 1000,
    };
    build_surface(&[], &options)
        .unwrap()
        .with_external_sources(sources([xp_surface(), season_surface()]))
        .unwrap()
}

fn sources<const N: usize>(
    surfaces: [LeaderboardSurface; N],
) -> impl Iterator<Item = Arc<dyn ExternalReadSource>> {
    surfaces
        .into_iter()
        .map(|surface| Arc::new(surface) as Arc<dyn ExternalReadSource>)
}

fn leaderboards(manifest: &DistributedClientManifest) -> Vec<ClientLeaderboard> {
    manifest
        .external
        .get(LEADERBOARDS_SECTION)
        .into_iter()
        .flatten()
        .map(|value| serde_json::from_value(value.clone()).unwrap())
        .collect()
}

fn role_manifest(role: &str) -> DistributedClientManifest {
    let selected = surface_for_role(&surfaces(), role, &Default::default()).unwrap();
    DistributedClientSurfaceExport::from_selected("leaderboards", selected)
        .unwrap()
        .manifest()
        .unwrap()
        .clone()
}

#[test]
fn board_queries_are_in_the_client_manifest_per_role() {
    let user = role_manifest("user");
    assert!(user.capabilities.live_queries);
    let user_boards = leaderboards(&user);
    let names = user_boards
        .iter()
        .flat_map(|leaderboard| leaderboard.roots.iter().map(|root| root.name.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "seasonLeaderboard",
            "xpLeaderboard",
            "xpLeaderboardAround",
            "xpMyRank"
        ]
    );
    let xp = user_boards.iter().find(|l| l.name == "xp").unwrap();
    assert_eq!(xp.entry_typename, "LeaderboardEntry");
    assert_eq!(xp.order, "high_first");
    assert_eq!((xp.default_first, xp.max_first, xp.max_radius), (3, 5, 2));
    let my_rank = xp.roots.iter().find(|r| r.name == "xpMyRank").unwrap();
    assert!(
        my_rank.arguments.is_empty(),
        "the member is never an argument"
    );
    assert!(my_rank.live && !my_rank.list);

    let moderator = role_manifest("moderator");
    let rank = leaderboards(&moderator)[0]
        .roots
        .clone()
        .into_iter()
        .find(|root| root.name == "xpRank")
        .unwrap();
    assert!(!rank.live);
    assert_eq!(rank.arguments[0].name, "member");

    let guest = role_manifest("guest");
    assert!(guest.external.is_empty());
    let json = serde_json::to_value(&guest).unwrap();
    assert!(json.get("external").is_none(), "absent when empty");

    // Round-trips through the strict manifest schema.
    let encoded = serde_json::to_string(&user).unwrap();
    let decoded: DistributedClientManifest = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, user);
    assert_ne!(user.schema_fingerprint, guest.schema_fingerprint);
}

#[test]
fn sdl_declares_the_entry_type_and_role_roots() {
    let user = surface_for_role(&surfaces(), "user", &Default::default()).unwrap();
    let sdl = graphql_sdl_from_surface(&user).unwrap();
    assert!(sdl
        .contains("type LeaderboardEntry {\n  rank: Int!\n  member: String!\n  score: Float!\n}"));
    assert!(sdl.contains("  xpLeaderboard(first: Int): [LeaderboardEntry!]!\n"));
    assert!(sdl.contains("  xpMyRank: LeaderboardEntry\n"));
    assert!(sdl.contains("  seasonLeaderboard(board: String!, first: Int): [LeaderboardEntry!]!\n"));
    assert!(!sdl.contains("xpRank"));
    assert!(sdl.contains("type Subscription {"));
}

/// With the causal client protocol on (as Mob Pit runs it), leaderboard
/// results carry an incomplete snapshot and, live, `snapshot` mode with reset.
#[tokio::test]
async fn protocol_envelopes_mark_leaderboards_as_snapshot_only() {
    let store = Arc::new(InMemoryLeaderboard::new());
    seed(&store).await;
    let repo = distributed::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    let catalog = distributed::table::ReadModelCatalog::new("leaderboards");
    let engine = GraphqlEngine::from_schema_catalog(&catalog, repo.pool().clone())
        .unwrap()
        .identity(IdentityConfig::dev_headers())
        .roles(&["user", "moderator"])
        .protocol_token_key([7; 32])
        .external_read_source(Arc::new(LeaderboardRoots::new(xp_surface(), store.clone())))
        .build()
        .expect("protocol engine");
    let cat = session("user", Some("cat"));

    let query = engine
        .execute(&cat, Request::new("{ xpMyRank { rank } }"))
        .await;
    assert!(query.errors.is_empty(), "{:?}", query.errors);
    let query = serde_json::to_value(&query).unwrap();
    let snapshot = &query["extensions"]["distributed"]["snapshot"];
    assert_eq!(snapshot["recordsComplete"], false, "{query}");
    assert_eq!(snapshot["indexesComparable"], false, "{query}");

    let mut request = Request::new("subscription { xpLeaderboard(first: 2) { member score } }");
    let differences = serde_json::json!({ "differences": true });
    request.extensions.insert(
        "distributed".into(),
        async_graphql::Value::from_json(differences).unwrap(),
    );
    let mut stream = engine.execute_stream(&cat, request);
    let mut next = async || {
        let frame = tokio::time::timeout(Duration::from_secs(60), stream.next())
            .await
            .unwrap()
            .unwrap();
        assert!(frame.errors.is_empty(), "{:?}", frame.errors);
        serde_json::to_value(&frame).unwrap()
    };
    let frame = next().await;
    let live = &frame["extensions"]["distributed"]["live"];
    assert_eq!(live["mode"], "snapshot", "{frame}");
    assert_eq!(live["reset"], true, "{frame}");

    // It asked for differences, and gets them like that of any live query.
    LeaderboardProjector::new(store, Arc::new(xp_changes))
        .with_change_listener(distributed_leaderboard::change_listener(&engine))
        .apply_event(&gained(1, "bob", 5))
        .await
        .unwrap();
    let changed = next().await;
    assert_eq!(
        changed["extensions"]["distributed"]["difference"],
        serde_json::json!({ "frame": 2, "change": {
            "items": [[0, 1], { "value": { "member": "bob", "score": 45.0 } }],
        } })
    );
    let shown = distributed::graphql::follow(Some(&frame), changed).unwrap();
    assert_eq!(
        shown["data"]["xpLeaderboard"],
        serde_json::json!([{ "member": "ann", "score": 50.0 }, { "member": "bob", "score": 45.0 }])
    );
}

/// The framework's manifest compiles with the CLI client compiler: the CLI
/// recomputes the same schema fingerprint and generates `leaderboards.ts`.
#[test]
fn the_cli_compiles_a_framework_leaderboard_manifest_into_the_ts_client() {
    use distributed::graphql::read;
    use distributed_cli::{
        compile_client, ClientCompileInput, ClientDocument, ClientSurfaceIdentity,
    };

    let items = distributed::table::TableSchema {
        model_name: "ItemView".into(),
        table_name: "items".into(),
        columns: vec![
            distributed::table::TableColumn {
                primary_key: true,
                ..distributed::table::TableColumn::new(
                    "id",
                    "id",
                    distributed::table::ColumnType::Text,
                )
            },
            distributed::table::TableColumn::new(
                "name",
                "name",
                distributed::table::ColumnType::Text,
            ),
        ],
        primary_key: distributed::table::PrimaryKey::new(["id"]),
        version_column: Some("_sourced_version".into()),
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: distributed::table::TableKind::ReadModel,
    };
    let options = SurfaceOptions {
        dialect: SurfaceDialect::Sqlite,
        aggregates: false,
        subscriptions: true,
        default_limit: 100,
        max_limit: 1000,
    };
    let surface = build_surface(&[items], &options)
        .unwrap()
        .with_external_sources(sources([xp_surface()]))
        .unwrap();
    let grants = std::collections::BTreeMap::from([("ItemView".to_string(), read().all_columns())]);
    let selected = surface_for_role(&surface, "user", &grants).unwrap();
    let manifest = DistributedClientSurfaceExport::from_selected("leaderboards", selected)
        .unwrap()
        .manifest_json_pretty()
        .unwrap();
    let project = compile_client(ClientCompileInput::new(
        serde_json::from_str(&manifest).unwrap(),
        ClientSurfaceIdentity::role("user"),
        vec![ClientDocument::new(
            "src/routes/items.graphql",
            "query Items { items { name } }",
        )],
    ))
    .expect("the CLI accepts the framework manifest");
    let leaderboards = project
        .files
        .iter()
        .find(|file| file.path == "leaderboards.ts")
        .expect("leaderboards.ts");
    assert!(leaderboards
        .contents
        .contains("export const XpMyRankLeaderboard = {"));
    assert!(leaderboards
        .contents
        .contains(r#"document: "query XpLeaderboardAround($radius: Int) { xpLeaderboardAround(radius: $radius) { rank member score } }","#));
}

/// The projector runs in another process (here: another bus connection and
/// no shared engine): it publishes `distributed.leaderboard.changed` on the
/// bus, and the GraphQL process's bus handlers drive `@live` from it.
#[tokio::test]
async fn live_boards_follow_a_projector_in_another_process_over_the_bus() {
    use distributed::bus::SqliteBus;
    use distributed::bus::{BusConsumer, RunOptions};
    use distributed::outbox_worker::BusPublisher;
    use distributed_leaderboard::LeaderboardChangePublisher;

    let path = std::env::temp_dir().join(format!(
        "distributed-board-notices-{}-{}.db",
        std::process::id(),
        UNIX_EPOCH.elapsed().unwrap().as_nanos()
    ));
    let url = format!("sqlite://{}?mode=rwc", path.display());
    let open = || async {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(
                url.parse::<sqlx::sqlite::SqliteConnectOptions>()
                    .unwrap()
                    .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
                    .busy_timeout(Duration::from_secs(5)),
            )
            .await
            .unwrap();
        let bus = SqliteBus::new(pool);
        bus.ensure_tables().await.unwrap();
        bus
    };

    // Shared board storage (Redis in production).
    let store = Arc::new(InMemoryLeaderboard::new());
    seed(&store).await;

    // GraphQL process: engine + bus handlers under its own consumer group.
    let engine = engine(store.clone()).await;
    let handlers = distributed_leaderboard::change_handlers(&engine, "graphql-1-boards");
    let graphql_bus = open().await;
    let consumer = tokio::spawn(async move {
        graphql_bus
            .subscribe(Arc::new(handlers), RunOptions::default())
            .await
    });

    // Projector process: no engine, only the bus.
    let projector_bus = open().await;
    let notices = LeaderboardChangePublisher::spawn(BusPublisher::new(Arc::new(projector_bus)), 64);
    let projection =
        |event: &DomainEventOccurrence| -> Result<Vec<LeaderboardChange>, LeaderboardError> {
            let body: XpGained = event
                .decode_body()
                .map_err(|error| LeaderboardError::invalid(error.to_string()))?;
            Ok(vec![LeaderboardChange::new(
                xp_board(),
                ScoreSubmission::new(body.player, f64::from(body.xp), ScorePolicy::Increment),
            )])
        };
    let projector = LeaderboardProjector::new(
        store.clone() as Arc<dyn LeaderboardStore>,
        Arc::new(projection),
    )
    .with_change_listener(notices.listener());

    let mut stream = engine.execute_stream(
        &session("user", Some("dan")),
        Request::new("subscription { xpLeaderboard(first: 2) { member score } }"),
    );
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&first.data).unwrap()["xpLeaderboard"][0]["member"],
        "ann"
    );

    projector.apply_event(&gained(1, "dan", 100)).await.unwrap();
    let pushed = tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("a projector in another process drives @live over the bus")
        .unwrap();
    assert_eq!(
        serde_json::to_value(&pushed.data).unwrap()["xpLeaderboard"],
        serde_json::json!([{ "member": "dan", "score": 120.0 }, { "member": "ann", "score": 50.0 }])
    );

    consumer.abort();
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

#[test]
fn an_application_manifest_carries_and_validates_its_leaderboards() {
    let spec = distributed::application::SurfaceSpec::from_surface("boards", &surfaces()).unwrap();
    assert_eq!(spec.contract.external[LEADERBOARDS_SECTION].len(), 2);
    let built = distributed::application::Application::new("boards")
        .surface(spec.clone())
        .build()
        .expect("a surface with leaderboards validates");
    let json = serde_json::to_value(built.manifest()).unwrap();
    assert!(json.to_string().contains("\"leaderboards\""));

    // Tampering with the leaderboard section breaks the surface fingerprint.
    let mut tampered = spec;
    tampered
        .contract
        .external
        .get_mut(LEADERBOARDS_SECTION)
        .unwrap()
        .pop();
    assert!(distributed::application::Application::new("boards")
        .surface(tampered)
        .build()
        .is_err());

    // Without leaderboards the section is absent (existing manifests keep
    // their bytes).
    let plain = distributed::application::SurfaceSpec::from_surface(
        "plain",
        &build_surface(
            &distributed::table::ReadModelCatalog::new("plain").tables,
            &SurfaceOptions::sqlite(),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(!serde_json::to_string(&plain).unwrap().contains("external"));
}

#[test]
fn attaching_sources_refuses_duplicates_and_root_collisions() {
    let empty = || build_surface(&[], &SurfaceOptions::sqlite()).unwrap();
    let duplicate = empty()
        .with_external_sources(sources([xp_surface(), xp_surface()]))
        .unwrap_err();
    assert!(duplicate.to_string().contains("duplicate"), "{duplicate}");
    // `xpMy` + `Rank` collides with `xp` + `MyRank`.
    let colliding = LeaderboardSurface::single("xpMy", &xp_board())
        .grant("moderator", LeaderboardGrant::read().rank_any_member());
    let collision = empty()
        .with_external_sources(sources([xp_surface(), colliding]))
        .unwrap_err();
    assert!(collision.to_string().contains("collides"), "{collision}");
    // Two sources share the entry type.
    assert!(empty()
        .with_external_sources(sources([xp_surface(), season_surface()]))
        .is_ok());
    let invalid = empty()
        .with_external_sources(sources([xp_surface().limits(0, 1, 1)]))
        .unwrap_err();
    assert!(invalid.to_string().contains("limits"), "{invalid}");
}
