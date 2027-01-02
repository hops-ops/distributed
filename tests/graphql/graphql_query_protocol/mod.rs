use distributed::graphql::IdentityConfig;
use std::sync::Arc;
use std::time::Duration;

use async_graphql::Request;
use base64::Engine as _;
use common::graphql::Db;
use common::{on_each_dialect, with_repository};
use distributed::bus::{Bus, InMemoryBus, Message, RunOptions};
use distributed::domain_event::{DomainEvent, DomainEventOccurrence, ExternalEventSource};
use distributed::graphql::{
    col, follow, read, GraphqlEngine, GraphqlPoolSource, ModelNormalization, ModelPermissions,
    SurfaceProjector,
};
use distributed::microsvc::{
    CausalProjectorContext, HandlerError, Routes, Service, Session, ROLE_KEY,
};
use distributed::projection_protocol::ProjectionChangeRetention;
use distributed::read_model::{ReadModel, ReadModelChange, RelationalReadModel};
use futures_util::{future::join_all, stream::BoxStream, SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
use tokio_tungstenite::tungstenite::Message as WsMessage;

const SERVICE_ID: &str = "query-protocol-fixture";
const FACT_NAME: &str = "query_protocol.item_changed";
const PROJECTOR_NAME: &str = "project_query_protocol_items";
const CHANGE_EPOCH: &str = "query-protocol-items-v1";
const ROW_ID: &str = "row-private-9007199254740993";
const LEGACY_ROW_ID: &str = "legacy-private-9007199254740995";
const HIDDEN_ALIAS_PREFIX: &str = "0__distributed_evidence_pk_";
const TEST_PROTOCOL_TOKEN_KEY: [u8; 32] = [0x7b; 32];
const LIVE_SUBSCRIPTION: &str = "subscription WatchCausalRows { causal_query_views { title } }";
const FILTERED_LIVE_SUBSCRIPTION: &str = r#"
subscription WatchFilteredRows {
  causal_query_views(where: { title: { _eq: "causal row" } }) { title }
}
"#;
const EMBEDDED_SERVICE_ID: &str = "embedded-query-protocol-fixture";
const EMBEDDED_FACT_NAME: &str = "query_protocol.embedded_item_changed";
const EMBEDDED_PROJECTOR_NAME: &str = "project_embedded_query_protocol_items";

#[derive(Clone, Debug, Default, Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "query_protocol.item_changed", version = 1)]
struct ItemChanged {
    id: String,
    title: String,
    #[serde(default)]
    delete: bool,
    #[serde(default)]
    recreate: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "causal_query_views", primary_key = ["id"])]
struct CausalQueryView {
    id: String,
    title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "legacy_query_views", primary_key = ["id"])]
struct LegacyQueryView {
    id: String,
    title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "query_protocol.embedded_item_changed", version = 1)]
struct EmbeddedItemChanged {
    key: i64,
    title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "embedded_query_views", primary_key = ["key"])]
struct EmbeddedQueryView {
    id: String,
    key: i64,
    title: String,
}

/// The delivery of `body` as the outbox publishes an external fact at
/// `position` of `stream`, caused by `causation_id`.
fn fact_message<E: DomainEvent + Serialize>(
    stream: &str,
    position: u64,
    causation_id: String,
    body: &E,
) -> Message {
    let occurrence = DomainEventOccurrence::capture_external(
        ExternalEventSource {
            producer: "query-protocol-fixture".into(),
            stream: stream.into(),
            position,
            key: "item".into(),
            variant: None,
        },
        std::time::UNIX_EPOCH,
        [(
            distributed::trace_context::CAUSATION_ID.to_string(),
            causation_id,
        )]
        .into(),
        body,
    )
    .expect("fixture occurrence");
    distributed::outbox::OutboxMessage::from_domain_event_occurrence(&occurrence)
        .expect("fixture outbox message")
        .into()
}

fn projector() -> SurfaceProjector {
    SurfaceProjector::new(PROJECTOR_NAME)
        .facts([FACT_NAME])
        .models(["CausalQueryView"])
}

fn embedded_projector() -> SurfaceProjector {
    SurfaceProjector::new(EMBEDDED_PROJECTOR_NAME)
        .facts([EMBEDDED_FACT_NAME])
        .models(["EmbeddedQueryView"])
}

fn user_session() -> Session {
    let mut session = Session::new();
    session.set(ROLE_KEY, "user");
    session
}

struct ProtocolFixture {
    repository: Db,
    bus: InMemoryBus,
    engine: GraphqlEngine,
}

fn projection_service(repository: &Db, bus: &InMemoryBus) -> Service {
    let declaration = projector();
    with_repository!(repository, repository => {
        let routes = Routes::new()
        .with_read_model_store(repository.clone())
        .causal_projector::<ItemChanged>(declaration)
        .model::<CausalQueryView>()
        .handle(
            |context: CausalProjectorContext, fact: ItemChanged| async move {
                let view = CausalQueryView {
                    id: fact.id,
                    title: fact.title,
                };
                if fact.recreate {
                    let tombstone = context
                        .tombstone_revision::<CausalQueryView>(view.primary_key()?)
                        .await?
                        .expect("recreate fixture requires its durable tombstone");
                    context.recreate(&view, &tombstone)?;
                } else if fact.delete {
                    let loaded = context
                        .load::<CausalQueryView>(view.primary_key()?)
                        .await?
                        .expect("delete fixture requires its projected row");
                    context
                        .delete::<CausalQueryView>(loaded.model.primary_key()?, &loaded.revision)?;
                } else {
                    context.project(&view).await?;
                }
                Ok::<(), HandlerError>(())
            },
        );
        Service::new()
            .named(SERVICE_ID)
            .routes(routes)
            .with_bus(bus.clone())
    })
}

fn embedded_projection_service(repository: &Db, bus: &InMemoryBus) -> Service {
    let declaration = embedded_projector();
    with_repository!(repository, repository => {
        let routes = Routes::new()
        .with_read_model_store(repository.clone())
        .causal_projector::<EmbeddedItemChanged>(declaration)
        .model::<EmbeddedQueryView>()
        .handle(
            |context: CausalProjectorContext, fact: EmbeddedItemChanged| async move {
                context
                    .project(&EmbeddedQueryView {
                        id: format!("embedded-{}", fact.key),
                        key: fact.key,
                        title: fact.title,
                    })
                    .await?;
                Ok::<(), HandlerError>(())
            },
        );
        Service::new()
            .named(EMBEDDED_SERVICE_ID)
            .routes(routes)
            .with_bus(bus.clone())
    })
}

async fn project_item(repository: &Db, bus: &InMemoryBus, sequence: u64, title: &str) {
    project_item_with_id(repository, bus, sequence, ROW_ID, title).await;
}

async fn project_item_with_id(
    repository: &Db,
    bus: &InMemoryBus,
    sequence: u64,
    id: &str,
    title: &str,
) {
    bus.publish_message(fact_message(
        "query-protocol",
        sequence,
        format!("query-protocol-command-{sequence}"),
        &ItemChanged {
            id: id.into(),
            title: title.into(),
            ..ItemChanged::default()
        },
    ))
    .await
    .expect("publish query protocol fact");
    projection_service(repository, bus)
        .run(RunOptions::until_idle())
        .await
        .expect("project query protocol fact");
}

async fn delete_item(repository: &Db, bus: &InMemoryBus, sequence: u64) {
    delete_item_with_id(repository, bus, sequence, ROW_ID).await;
}

async fn delete_item_with_id(repository: &Db, bus: &InMemoryBus, sequence: u64, id: &str) {
    bus.publish_message(fact_message(
        "query-protocol",
        sequence,
        format!("query-protocol-command-{sequence}"),
        &ItemChanged {
            id: id.into(),
            title: "deleted row".into(),
            delete: true,
            ..ItemChanged::default()
        },
    ))
    .await
    .expect("publish query protocol delete fact");
    projection_service(repository, bus)
        .run(RunOptions::until_idle())
        .await
        .expect("delete query protocol row");
}

async fn recreate_item(repository: &Db, bus: &InMemoryBus, sequence: u64, title: &str) {
    bus.publish_message(fact_message(
        "query-protocol",
        sequence,
        format!("query-protocol-command-{sequence}"),
        &ItemChanged {
            id: ROW_ID.into(),
            title: title.into(),
            recreate: true,
            ..ItemChanged::default()
        },
    ))
    .await
    .expect("publish query protocol recreate fact");
    projection_service(repository, bus)
        .run(RunOptions::until_idle())
        .await
        .expect("recreate query protocol row");
}

async fn protocol_fixture_with_rows(db: Db) -> ProtocolFixture {
    protocol_fixture_with_retention(db, 1).await
}

async fn protocol_fixture_with_retention(db: Db, retention: u64) -> ProtocolFixture {
    let fixture = protocol_fixture_before_the_first_write(db, retention).await;
    project_item(&fixture.repository, &fixture.bus, 1, "causal row").await;
    fixture
}

/// The projector's partition does not exist until its first write.
async fn protocol_fixture_before_the_first_write(db: Db, retention: u64) -> ProtocolFixture {
    let repository = db.with_projection_change_retention(
        ProjectionChangeRetention::new(retention)
            .expect("positive retained projection change count"),
    );
    repository.seed::<CausalQueryView>([]).await;
    repository
        .seed([LegacyQueryView {
            id: LEGACY_ROW_ID.into(),
            title: "legacy row".into(),
        }])
        .await;

    let bus = InMemoryBus::new();
    let engine = protocol_engine(repository.pool(), repository.read_model_changes());
    ProtocolFixture {
        repository,
        bus,
        engine,
    }
}

fn protocol_engine(
    source: GraphqlPoolSource,
    changes: tokio::sync::broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngine {
    GraphqlEngine::builder(source)
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<CausalQueryView>(
            ModelPermissions::new().grant("user", read().all_columns().aggregations()),
        )
        .model::<LegacyQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector()])
        .change_stream(changes)
        .build()
        .expect("query protocol GraphQL engine")
}

fn wire_response(response: async_graphql::Response) -> Value {
    assert!(
        !response.is_err(),
        "unexpected GraphQL errors: {:?}",
        response.errors
    );
    serde_json::to_value(response).expect("GraphQL wire response")
}

fn distributed_envelope(response: &Value) -> &Value {
    response
        .get("extensions")
        .and_then(|extensions| extensions.get("distributed"))
        .unwrap_or_else(|| panic!("missing extensions.distributed: {response}"))
}

fn assert_opaque_token(token: &Value, purpose: &str) {
    let token = token
        .as_str()
        .unwrap_or_else(|| panic!("missing {purpose} token: {token}"));
    let segments = token.split('.').collect::<Vec<_>>();
    assert_eq!(segments.len(), 3, "bounded opaque token: {token}");
    assert_eq!(segments[0], "v1");
    assert_eq!(segments[1], purpose);
    let mac = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segments[2])
        .unwrap_or_else(|error| panic!("invalid opaque token MAC `{token}`: {error}"));
    assert_eq!(mac.len(), 32, "HMAC-SHA256 token: {token}");
    assert_eq!(
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(mac),
        segments[2],
        "token MAC must use canonical unpadded base64url"
    );
    for private in [ROW_ID, LEGACY_ROW_ID, CHANGE_EPOCH] {
        assert!(
            !token.contains(private),
            "opaque token disclosed private scope material `{private}`: {token}"
        );
    }
}

/// How long to wait for an event before calling it lost. A starved machine makes
/// a wait longer, never wrong. Engines and gateways get it as their own time
/// limits where those would end a wait first. It is under the 300 s at which
/// nextest kills a test, so a hang still says what it waited for.
const HUNG: Duration = Duration::from_secs(200);

/// Wait until `read` gives `expected`, for counters, which signal no change.
async fn reaches<T: PartialEq + std::fmt::Debug>(what: &str, read: impl Fn() -> T, expected: T) {
    let _ = tokio::time::timeout(HUNG, async {
        while read() != expected {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(read(), expected, "{what}");
}

/// Options of a gateway whose requests may take as long as the test waits.
fn patient_gateway() -> distributed::gateway::native::NativeOptions {
    let mut options = distributed::gateway::native::NativeOptions::new("http://public.invalid");
    options.limits.response_header_timeout = HUNG;
    options.limits.read_timeout = HUNG;
    options.limits.idle_timeout = HUNG;
    options
}

async fn next_wire_frame(stream: &mut BoxStream<'static, async_graphql::Response>) -> Value {
    let response = tokio::time::timeout(HUNG, stream.next())
        .await
        .expect("timeout waiting for GraphQL subscription frame")
        .expect("GraphQL subscription ended");
    wire_response(response)
}

fn request_with_resume(document: &str, cursors: Value) -> Request {
    serde_json::from_value(json!({
        "query": document,
        "extensions": {
            "distributed": {
                "resume": {
                    "cursors": cursors
                }
            }
        }
    }))
    .expect("valid GraphQL request with distributed resume extension")
}

fn assert_live_frame(
    response: &Value,
    root_field: &str,
    expected_title: &str,
    expected_position: &str,
    expected_reset: bool,
) -> Value {
    assert_eq!(
        response["data"][root_field],
        json!([{ "title": expected_title }]),
        "{response}"
    );
    let distributed = distributed_envelope(response);
    let snapshot = &distributed["snapshot"];
    assert_eq!(snapshot["recordsComplete"], true, "{response}");
    assert_eq!(snapshot["indexesComparable"], true, "{response}");
    assert_eq!(snapshot["indexes"].as_array().map(Vec::len), Some(1));
    assert_eq!(snapshot["indexes"][0]["projection"], PROJECTOR_NAME);
    assert_eq!(snapshot["indexes"][0]["position"], expected_position);

    let live = &distributed["live"];
    assert_eq!(live["mode"], "resumable", "{response}");
    assert_eq!(live["reset"], expected_reset, "{response}");
    assert_eq!(live["cursors"].as_array().map(Vec::len), Some(1));
    assert_eq!(live["cursors"][0]["projection"], PROJECTOR_NAME);
    assert_eq!(live["cursors"][0]["position"], expected_position);
    assert_eq!(
        live["cursors"][0], snapshot["indexes"][0]["resume"],
        "the live cursor and authoritative snapshot index must describe one position"
    );
    live["cursors"].clone()
}

fn tamper_first_cursor_token(mut cursors: Value) -> Value {
    let token = cursors[0]["token"]
        .as_str()
        .expect("live cursor token")
        .to_string();
    let mut bytes = token.into_bytes();
    let mac_start = bytes
        .iter()
        .rposition(|byte| *byte == b'.')
        .expect("token purpose separator")
        + 1;
    bytes[mac_start] = if bytes[mac_start] == b'A' { b'B' } else { b'A' };
    cursors[0]["token"] =
        Value::String(String::from_utf8(bytes).expect("opaque token remains ASCII"));
    cursors
}

pub async fn projected_query_emits_exact_record_and_index_revisions_without_key_leaks(db: Db) {
    // `_db` holds the Postgres test schema the engine reads from.
    let ProtocolFixture {
        engine,
        repository: _db,
        ..
    } = protocol_fixture_with_rows(db).await;
    let response = wire_response(
        engine
            .execute(
                &user_session(),
                Request::new("query QuerySnapshot { aliasedRows: causal_query_views { title } }"),
            )
            .await,
    );

    assert_eq!(
        response["data"],
        json!({ "aliasedRows": [{ "title": "causal row" }] })
    );
    let serialized = response.to_string();
    assert!(
        !serialized.contains(HIDDEN_ALIAS_PREFIX),
        "compiler evidence alias leaked into GraphQL: {response}"
    );
    assert!(
        !serialized.contains(ROW_ID),
        "an omitted primary key leaked through protocol metadata: {response}"
    );

    let distributed = distributed_envelope(&response);
    assert_eq!(distributed["protocolVersion"], 1);
    assert!(distributed.get("command").is_none());
    assert!(distributed.get("live").is_none());
    assert_opaque_token(&distributed["cacheScope"], "cache-scope");

    let snapshot = &distributed["snapshot"];
    assert_eq!(snapshot["recordsComplete"], true);
    assert_eq!(snapshot["indexesComparable"], true);
    assert!(snapshot.get("complete").is_none());
    assert_eq!(snapshot["observations"], json!([]));
    assert_opaque_token(&snapshot["scopeToken"], "query-snapshot");

    let records = snapshot["records"].as_array().expect("record revisions");
    assert_eq!(records.len(), 1, "{snapshot}");
    let record = &records[0];
    assert_eq!(record["path"], json!(["aliasedRows", "0"]));
    assert_eq!(record["model"], "CausalQueryView");
    assert_eq!(record["incarnation"], "1");
    assert_eq!(record["revision"], "1");
    assert_eq!(record["tombstone"], false);
    assert_opaque_token(&record["scopeToken"], "record-revision");

    let indexes = snapshot["indexes"].as_array().expect("index revisions");
    assert_eq!(indexes.len(), 1, "{snapshot}");
    let index = &indexes[0];
    assert_eq!(index["projection"], PROJECTOR_NAME);
    assert_eq!(index["position"], "1");
    assert_opaque_token(&index["scopeToken"], "query-index");
    assert_eq!(index["resume"]["projection"], PROJECTOR_NAME);
    assert_eq!(index["resume"]["position"], "1");
    assert_opaque_token(&index["resume"]["token"], "live-resume");

    let tokens = [
        snapshot["scopeToken"].as_str().unwrap(),
        record["scopeToken"].as_str().unwrap(),
        index["scopeToken"].as_str().unwrap(),
        index["resume"]["token"].as_str().unwrap(),
    ];
    for (offset, token) in tokens.iter().enumerate() {
        assert!(
            !tokens[..offset].contains(token),
            "purpose-separated protocol tokens must not alias: {tokens:?}"
        );
    }
}

pub async fn count_only_aggregate_emits_no_unselected_node_record_evidence(db: Db) {
    // `_db` holds the Postgres test schema the engine reads from.
    let ProtocolFixture {
        engine,
        repository: _db,
        ..
    } = protocol_fixture_with_rows(db).await;
    let response = wire_response(
        engine
            .execute(
                &user_session(),
                Request::new(
                    "query CountOnly {
                        stats: causal_query_views_aggregate {
                            __typename
                            totals: aggregate {
                                __typename
                                total: count
                            }
                        }
                    }",
                ),
            )
            .await,
    );

    assert_eq!(
        response["data"],
        json!({
            "stats": {
                "__typename": "causal_query_views_aggregate",
                "totals": {
                    "__typename": "causal_query_views_aggregate_fields",
                    "total": 1
                }
            }
        }),
        "{response}"
    );
    let snapshot = &distributed_envelope(&response)["snapshot"];
    assert_eq!(snapshot["recordsComplete"], true, "{snapshot}");
    assert_eq!(snapshot["indexesComparable"], true, "{snapshot}");
    assert_eq!(snapshot["records"], json!([]), "{snapshot}");
    assert_eq!(snapshot["indexes"].as_array().map(Vec::len), Some(1));
    assert_eq!(snapshot["indexes"][0]["projection"], PROJECTOR_NAME);
}

pub async fn aggregate_node_aliases_drive_data_and_exact_record_paths(db: Db) {
    // `_db` holds the Postgres test schema the engine reads from.
    let ProtocolFixture {
        engine,
        repository: _db,
        ..
    } = protocol_fixture_with_rows(db).await;
    let response = wire_response(
        engine
            .execute(
                &user_session(),
                Request::new(
                    "query AliasedAggregateNodes {
                        stats: causal_query_views_aggregate {
                            firstTotals: aggregate { firstCount: count }
                            secondTotals: aggregate { secondCount: count }
                            rowsAlias: nodes { heading: title }
                            otherRowsAlias: nodes { alternateHeading: title }
                        }
                    }",
                ),
            )
            .await,
    );

    assert_eq!(
        response["data"],
        json!({
            "stats": {
                "firstTotals": { "firstCount": 1 },
                "secondTotals": { "secondCount": 1 },
                "rowsAlias": [{ "heading": "causal row" }],
                "otherRowsAlias": [{ "alternateHeading": "causal row" }]
            }
        }),
        "{response}"
    );
    let snapshot = &distributed_envelope(&response)["snapshot"];
    let records = snapshot["records"].as_array().expect("record revisions");
    assert_eq!(records.len(), 2, "{snapshot}");
    assert_eq!(records[0]["path"], json!(["stats", "rowsAlias", "0"]));
    assert_eq!(records[0]["model"], "CausalQueryView");
    assert_eq!(records[1]["path"], json!(["stats", "otherRowsAlias", "0"]));
    assert_eq!(records[1]["model"], "CausalQueryView");
}

pub async fn embedded_models_emit_index_evidence_without_record_evidence(db: Db) {
    let repository = db;
    repository.seed::<EmbeddedQueryView>([]).await;

    let bus = InMemoryBus::new();
    bus.publish_message(fact_message(
        "embedded-query-protocol",
        1,
        "embedded-query-protocol-command-1".into(),
        &EmbeddedItemChanged {
            key: 42,
            title: "embedded row".into(),
        },
    ))
    .await
    .expect("publish embedded query protocol fact");
    embedded_projection_service(&repository, &bus)
        .run(RunOptions::until_idle())
        .await
        .expect("project embedded query protocol fact");

    let engine = GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(EMBEDDED_SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<EmbeddedQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([embedded_projector()])
        .change_stream(repository.read_model_changes())
        .build()
        .expect("embedded query protocol GraphQL engine");
    let client_manifest = engine
        .client_manifest_for_role("user")
        .expect("embedded client manifest");
    assert!(matches!(
        &client_manifest.models[0].normalization,
        ModelNormalization::Embedded
    ));

    let response = wire_response(
        engine
            .execute(
                &user_session(),
                Request::new(
                    "query EmbeddedSnapshot {
                        embeddedRows: embedded_query_views { heading: title }
                    }",
                ),
            )
            .await,
    );
    assert_eq!(
        response["data"],
        json!({ "embeddedRows": [{ "heading": "embedded row" }] }),
        "{response}"
    );
    let serialized = response.to_string();
    assert!(!serialized.contains(HIDDEN_ALIAS_PREFIX), "{response}");
    let snapshot = &distributed_envelope(&response)["snapshot"];
    assert_eq!(snapshot["recordsComplete"], true, "{snapshot}");
    assert_eq!(snapshot["indexesComparable"], true, "{snapshot}");
    assert_eq!(snapshot["records"], json!([]), "{snapshot}");
    assert_eq!(snapshot["indexes"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        snapshot["indexes"][0]["projection"],
        EMBEDDED_PROJECTOR_NAME
    );
    assert_eq!(snapshot["indexes"][0]["position"], "1");
}

pub async fn query_evidence_chunks_129_unique_rows_inside_one_snapshot(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    for sequence in 2_u64..=129 {
        fixture
            .bus
            .publish_message(fact_message(
                "query-protocol-bulk",
                sequence,
                format!("query-protocol-bulk-command-{sequence}"),
                &ItemChanged {
                    id: format!("bulk-row-{sequence:03}"),
                    title: format!("bulk title {sequence}"),
                    ..ItemChanged::default()
                },
            ))
            .await
            .expect("publish bulk query protocol fact");
    }
    projection_service(&fixture.repository, &fixture.bus)
        .run(RunOptions::until_idle())
        .await
        .expect("project bulk query protocol facts");

    let response = wire_response(
        fixture
            .engine
            .execute(
                &user_session(),
                Request::new(
                    "query QueryEvidenceBatchBoundary { causal_query_views(limit: 129) { title } }",
                ),
            )
            .await,
    );
    assert_eq!(
        response["data"]["causal_query_views"]
            .as_array()
            .map(Vec::len),
        Some(129),
        "{response}"
    );
    let snapshot = &distributed_envelope(&response)["snapshot"];
    assert_eq!(snapshot["recordsComplete"], true, "{snapshot}");
    assert_eq!(snapshot["indexesComparable"], true, "{snapshot}");
    assert_eq!(snapshot["records"].as_array().map(Vec::len), Some(129));
}

pub async fn matching_query_and_live_plans_share_snapshot_scope_not_operation_hash(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let query = wire_response(
        fixture
            .engine
            .execute(
                &user_session(),
                Request::new("query ReadCausalRows { causal_query_views { title } }"),
            )
            .await,
    );
    let mut live_stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let live = next_wire_frame(&mut live_stream).await;
    let query_protocol = distributed_envelope(&query);
    let live_protocol = distributed_envelope(&live);

    assert_ne!(
        query_protocol["operation"], live_protocol["operation"],
        "transport operation hashes remain exact document drift fences"
    );
    assert_eq!(
        query_protocol["snapshot"]["scopeToken"], live_protocol["snapshot"]["scopeToken"],
        "matching compiler plans must share one comparable query/live snapshot scope"
    );
    assert_eq!(
        query_protocol["snapshot"]["indexes"], live_protocol["snapshot"]["indexes"],
        "matching plans at one head must carry identical index evidence"
    );
}

pub async fn live_subscription_accepts_an_exact_resume_without_reset(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let mut initial_stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut initial_stream).await;
    let initial_cursors =
        assert_live_frame(&initial, "causal_query_views", "causal row", "1", false);
    drop(initial_stream);

    let mut resumed_stream = fixture.engine.execute_stream(
        &user_session(),
        request_with_resume(LIVE_SUBSCRIPTION, initial_cursors.clone()),
    );
    let resumed = next_wire_frame(&mut resumed_stream).await;
    let resumed_cursors =
        assert_live_frame(&resumed, "causal_query_views", "causal row", "1", false);
    assert_eq!(
        resumed_cursors, initial_cursors,
        "an exact reconnect must remain in the same operation and projection scope"
    );
}

/// A live query opened before the projection's first write is positioned
/// before that write: it receives the write as an ordinary replayed update.
pub async fn live_subscription_opened_before_the_first_write_receives_it_without_reset(db: Db) {
    let fixture = protocol_fixture_before_the_first_write(db, 8).await;
    let mut stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let empty = next_wire_frame(&mut stream).await;
    assert_eq!(empty["data"]["causal_query_views"], json!([]), "{empty}");
    let before = distributed_envelope(&empty);
    assert_eq!(before["live"]["mode"], "resumable", "{empty}");
    assert_eq!(before["live"]["reset"], false, "{empty}");
    assert_eq!(before["live"]["cursors"][0]["position"], "0", "{empty}");
    assert_eq!(before["snapshot"]["indexesComparable"], true, "{empty}");
    let scope_before_the_partition = before["snapshot"]["indexes"][0]["scopeToken"].clone();

    project_item(&fixture.repository, &fixture.bus, 1, "first row").await;

    let first = next_wire_frame(&mut stream).await;
    assert_live_frame(&first, "causal_query_views", "first row", "1", false);
    let after = distributed_envelope(&first);
    assert_eq!(
        after["snapshot"]["indexes"][0]["scopeToken"], scope_before_the_partition,
        "the position before the first write and the positions after it are one comparable scope"
    );
    assert_eq!(
        after["snapshot"]["observations"].as_array().map(Vec::len),
        Some(1),
        "the first write is replayed as a change, not hidden behind a reset: {first}"
    );

    // A client that kept the cursor issued before the partition existed and
    // reconnects after the write resumes from it as well.
    let mut reconnected = fixture.engine.execute_stream(
        &user_session(),
        request_with_resume(LIVE_SUBSCRIPTION, before["live"]["cursors"].clone()),
    );
    let resumed = next_wire_frame(&mut reconnected).await;
    assert_live_frame(&resumed, "causal_query_views", "first row", "1", false);
}

pub async fn live_subscription_tampering_and_wrong_scope_reset_without_errors(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let mut initial_stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut initial_stream).await;
    let initial_cursors =
        assert_live_frame(&initial, "causal_query_views", "causal row", "1", false);
    let initial_snapshot_scope = distributed_envelope(&initial)["snapshot"]["scopeToken"].clone();
    drop(initial_stream);

    let tampered_cursors = tamper_first_cursor_token(initial_cursors.clone());
    let mut tampered_stream = fixture.engine.execute_stream(
        &user_session(),
        request_with_resume(LIVE_SUBSCRIPTION, tampered_cursors.clone()),
    );
    let tampered = next_wire_frame(&mut tampered_stream).await;
    let tampered_fallback_cursors =
        assert_live_frame(&tampered, "causal_query_views", "causal row", "1", true);
    assert_eq!(
        tampered_fallback_cursors, initial_cursors,
        "fallback must issue the authoritative current cursor, not echo tampered metadata"
    );
    assert_ne!(tampered_fallback_cursors, tampered_cursors);
    drop(tampered_stream);

    let mut wrong_scope_stream = fixture.engine.execute_stream(
        &user_session(),
        request_with_resume(FILTERED_LIVE_SUBSCRIPTION, initial_cursors.clone()),
    );
    let wrong_scope = next_wire_frame(&mut wrong_scope_stream).await;
    let wrong_scope_cursors =
        assert_live_frame(&wrong_scope, "causal_query_views", "causal row", "1", true);
    assert_ne!(
        distributed_envelope(&wrong_scope)["snapshot"]["scopeToken"],
        initial_snapshot_scope,
        "a different logical filter must receive its own authoritative snapshot scope"
    );
    assert_ne!(
        wrong_scope_cursors, initial_cursors,
        "a cursor must never cross operation-instance scopes"
    );
}

pub async fn live_subscription_out_of_window_resume_resets_to_current_snapshot(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let mut initial_stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut initial_stream).await;
    let stale_cursors = assert_live_frame(&initial, "causal_query_views", "causal row", "1", false);
    drop(initial_stream);

    project_item(&fixture.repository, &fixture.bus, 2, "causal row 2").await;
    project_item(&fixture.repository, &fixture.bus, 3, "causal row 3").await;
    let compacted_through = fixture
        .repository
        .scalar_i64("SELECT compacted_through FROM projection_partitions")
        .await;
    assert_eq!(
        compacted_through, 2,
        "position 1 must be strictly outside the retained resume window"
    );

    let mut resumed_stream = fixture.engine.execute_stream(
        &user_session(),
        request_with_resume(LIVE_SUBSCRIPTION, stale_cursors.clone()),
    );
    let resumed = next_wire_frame(&mut resumed_stream).await;
    let current_cursors =
        assert_live_frame(&resumed, "causal_query_views", "causal row 3", "3", true);
    assert_ne!(
        current_cursors, stale_cursors,
        "the reset frame must carry only the current authoritative cursor"
    );
}

fn asking_for_differences(document: &str) -> Request {
    let mut request = Request::new(document);
    let ask = async_graphql::Value::from_json(json!({ "differences": true }));
    request
        .extensions
        .insert("distributed".into(), ask.expect("a JSON value"));
    request
}

/// The same window can close between two frames of one subscription. The next
/// one has lost evidence, so it is complete, and differences follow it.
pub async fn a_frame_after_a_closed_resume_window_is_complete(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let (tell, changes) = tokio::sync::broadcast::channel(4);
    let engine = protocol_engine(fixture.repository.graphql_pool().into(), changes);
    let mut stream =
        engine.execute_stream(&user_session(), asking_for_differences(LIVE_SUBSCRIPTION));
    let first = next_wire_frame(&mut stream).await;
    assert_live_frame(&first, "causal_query_views", "causal row", "1", false);
    assert_eq!(distributed_envelope(&first)["live"]["frame"], 1);

    for (sequences, number, reset) in [(2..=2, 2, false), (3..=4, 3, true), (5..=5, 4, false)] {
        let title = format!("causal row {}", sequences.end());
        for sequence in sequences.clone() {
            let title = format!("causal row {sequence}");
            project_item(&fixture.repository, &fixture.bus, sequence, &title).await;
        }
        tell.send(ReadModelChange::new(["causal_query_views"]))
            .expect("the engine listens");
        let frame = next_wire_frame(&mut stream).await;
        if reset {
            let position = sequences.end().to_string();
            assert_live_frame(&frame, "causal_query_views", &title, &position, true);
            assert_eq!(distributed_envelope(&frame)["live"]["frame"], number);
        } else {
            let difference = &distributed_envelope(&frame)["difference"];
            assert_eq!(difference["frame"], number, "{frame}");
            let revision = sequences.end().to_string();
            assert_eq!(
                difference["change"],
                json!({ "items": [[0, {
                    "fields": { "title": { "value": title } }, "revision": ["1", revision]
                }]] })
            );
            assert_eq!(
                difference["observations"][0]["causationId"],
                format!("query-protocol-command-{revision}")
            );
        }
    }
}

/// A minimum is met by the complete frame that every difference follows.
#[cfg(feature = "gateway")]
pub async fn a_live_query_with_a_minimum_gets_differences(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let engine = &fixture.engine;
    let request = || asking_for_differences(LIVE_SUBSCRIPTION);
    let identity = engine
        .delivery_identity(&user_session(), &request())
        .unwrap();
    let shown = next_wire_frame(&mut engine.execute_stream(&user_session(), request())).await;
    let index = &distributed_envelope(&shown)["snapshot"]["indexes"][0];
    let with_minimum = |position: &str| {
        let freshness = json!({
            "version": 1, "schemaHash": identity.schema_hash,
            "protocolHash": identity.protocol_hash,
            "authorizationGeneration": identity.authorization_generation,
            "cacheScope": identity.cache_scope, "pending": [],
            "minimum": [{
                "kind": "index", "projection": index["projection"],
                "scopeToken": index["scopeToken"], "position": position,
            }]
        });
        let mut request = request();
        request.extensions.insert(
            "gatewayFreshness".into(),
            async_graphql::Value::from_json(freshness).unwrap(),
        );
        engine.execute_stream(&user_session(), request)
    };
    let mut early = with_minimum("2");
    let refused = early.next().await.expect("a frame");
    assert_eq!(
        serde_json::to_value(refused).unwrap()["errors"][0]["extensions"]["code"],
        "FRESHNESS_PENDING"
    );
    let mut stream = with_minimum("1");
    let first = next_wire_frame(&mut stream).await;
    assert_live_frame(&first, "causal_query_views", "causal row", "1", false);
    project_item(&fixture.repository, &fixture.bus, 2, "causal row 2").await;
    let second = next_wire_frame(&mut stream).await;
    assert_eq!(
        distributed_envelope(&second)["difference"]["frame"],
        2,
        "{second}"
    );
}

pub async fn live_subscription_frames_keep_data_and_metadata_in_fifo_order(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let mut stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));

    let first = next_wire_frame(&mut stream).await;
    let first_cursors = assert_live_frame(&first, "causal_query_views", "causal row", "1", false);

    fixture
        .repository
        .publish_read_model_change(distributed::read_model::ReadModelChange::new([
            "causal_query_views",
        ]));
    assert!(
        tokio::time::timeout(Duration::from_millis(350), stream.next())
            .await
            .is_err(),
        "a redundant invalidation must be hash-gated without queuing orphaned frame metadata"
    );

    project_item(&fixture.repository, &fixture.bus, 2, "causal row 2").await;
    let second = next_wire_frame(&mut stream).await;
    let second_cursors =
        assert_live_frame(&second, "causal_query_views", "causal row 2", "2", false);

    project_item(&fixture.repository, &fixture.bus, 3, "causal row 3").await;
    let third = next_wire_frame(&mut stream).await;
    let third_cursors = assert_live_frame(&third, "causal_query_views", "causal row 3", "3", false);

    assert_ne!(first_cursors, second_cursors);
    assert_ne!(second_cursors, third_cursors);
    let second_snapshot = &distributed_envelope(&second)["snapshot"];
    assert_eq!(
        second_snapshot["observations"],
        json!([{
            "causationId": "query-protocol-command-2",
            "projection": PROJECTOR_NAME,
            "model": "CausalQueryView",
            "scopeToken": second_snapshot["observations"][0]["scopeToken"].clone()
        }]),
        "the live suffix must carry exact causation evidence"
    );
    assert_opaque_token(
        &second_snapshot["observations"][0]["scopeToken"],
        "projection-obligation",
    );
    assert!(
        second_snapshot["records"]
            .as_array()
            .expect("second frame record revisions")
            .iter()
            .any(|record| {
                record["path"] == json!(["causal_query_views", "0"])
                    && record["incarnation"] == "1"
                    && record["revision"] == "2"
                    && record["tombstone"] == false
            }),
        "the current row path must carry the final record fence: {second}"
    );
    assert_eq!(
        distributed_envelope(&first)["snapshot"]["indexes"][0]["position"],
        "1",
        "later metadata must not bleed into the first emitted response"
    );
    assert_eq!(
        distributed_envelope(&second)["snapshot"]["indexes"][0]["position"],
        "2",
        "the second response must retain its own immutable frame metadata"
    );
}

async fn rename_causal_table(repository: &Db, from: &str, to: &str) {
    repository
        .execute(format!("ALTER TABLE {from} RENAME TO {to}"))
        .await;
}

/// A failure frame is error-only, carries the valid base envelope, and has no
/// snapshot, live or command metadata (`docs/live-query-delivery.md`).
fn assert_live_failure_frame(response: async_graphql::Response) {
    assert!(response.is_err(), "expected a failed live execution");
    let response = serde_json::to_value(response).expect("GraphQL wire response");
    assert!(
        response.get("data").is_none_or(Value::is_null),
        "a failure frame carries no result data: {response}"
    );
    let errors = response["errors"].as_array().expect("failure errors");
    assert!(!errors.is_empty(), "{response}");
    assert!(
        errors.iter().all(|error| error["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())),
        "{response}"
    );
    let distributed = distributed_envelope(&response);
    assert_eq!(distributed["protocolVersion"], 1, "{response}");
    for field in [
        "schemaHash",
        "authorizationGeneration",
        "cacheScope",
        "operation",
    ] {
        assert!(
            distributed[field]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
            "failure frame base envelope requires `{field}`: {response}"
        );
    }
    assert!(
        distributed
            .get("trustedPresets")
            .is_none_or(Value::is_array),
        "{response}"
    );
    for field in ["snapshot", "live", "command"] {
        assert!(
            distributed.get(field).is_none(),
            "failure frame must not carry `{field}`: {response}"
        );
    }
}

async fn assert_stream_ended(stream: &mut BoxStream<'static, async_graphql::Response>) {
    let next = tokio::time::timeout(HUNG, stream.next())
        .await
        .expect("a failed live subscription must complete");
    assert!(
        next.is_none(),
        "a failure frame is terminal; unexpected frame: {:?}",
        next.map(serde_json::to_value)
    );
}

pub async fn live_subscription_initial_failure_is_one_terminal_error_only_frame(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    rename_causal_table(
        &fixture.repository,
        "causal_query_views",
        "causal_query_views_offline",
    )
    .await;
    let mut stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));

    let failure = tokio::time::timeout(HUNG, stream.next())
        .await
        .expect("timeout waiting for failure frame")
        .expect("a failed live execution still emits one frame");
    assert_live_failure_frame(failure);
    assert_stream_ended(&mut stream).await;
}

pub async fn live_subscription_refresh_failure_is_terminal_and_never_takes_later_metadata(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let mut stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let first = next_wire_frame(&mut stream).await;
    assert_live_frame(&first, "causal_query_views", "causal row", "1", false);

    rename_causal_table(
        &fixture.repository,
        "causal_query_views",
        "causal_query_views_offline",
    )
    .await;
    fixture
        .repository
        .publish_read_model_change(distributed::read_model::ReadModelChange::new([
            "causal_query_views",
        ]));
    // Leave the failure unconsumed while storage recovers and a new projection
    // commits. A producer that kept running would enqueue that result's
    // snapshot/live metadata ahead of the failure response's envelope.
    tokio::time::sleep(Duration::from_millis(400)).await;
    rename_causal_table(
        &fixture.repository,
        "causal_query_views_offline",
        "causal_query_views",
    )
    .await;
    project_item(&fixture.repository, &fixture.bus, 2, "causal row 2").await;
    tokio::time::sleep(Duration::from_millis(400)).await;

    let failure = tokio::time::timeout(HUNG, stream.next())
        .await
        .expect("timeout waiting for failure frame")
        .expect("the refresh failure is delivered");
    assert_live_failure_frame(failure);
    assert_stream_ended(&mut stream).await;
}

pub async fn live_subscription_replays_delete_tombstone_and_observation(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let mut stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut stream).await;
    assert_live_frame(&initial, "causal_query_views", "causal row", "1", false);

    delete_item(&fixture.repository, &fixture.bus, 2).await;
    let deleted = next_wire_frame(&mut stream).await;
    assert_eq!(
        deleted["data"]["causal_query_views"],
        json!([]),
        "{deleted}"
    );
    let distributed = distributed_envelope(&deleted);
    assert_eq!(distributed["live"]["mode"], "resumable");
    assert_eq!(distributed["live"]["reset"], false);
    assert_eq!(distributed["live"]["cursors"][0]["position"], "2");
    assert_eq!(distributed["snapshot"]["indexes"][0]["position"], "2");

    let tombstone = distributed["snapshot"]["records"]
        .as_array()
        .expect("delete record metadata")
        .iter()
        .find(|record| record["tombstone"] == true)
        .unwrap_or_else(|| panic!("delete frame omitted its tombstone: {deleted}"));
    assert!(tombstone.get("path").is_none(), "{tombstone}");
    assert_eq!(tombstone["model"], "CausalQueryView");
    assert_eq!(tombstone["incarnation"], "1");
    assert_eq!(tombstone["revision"], "2");
    assert_opaque_token(&tombstone["scopeToken"], "record-revision");

    let observation = &distributed["snapshot"]["observations"][0];
    assert_eq!(observation["causationId"], "query-protocol-command-2");
    assert_eq!(observation["projection"], PROJECTOR_NAME);
    assert_eq!(observation["model"], "CausalQueryView");
    assert_opaque_token(&observation["scopeToken"], "projection-obligation");
}

pub async fn live_subscription_emits_pathless_fence_when_a_record_leaves_the_result(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let mut stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(FILTERED_LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut stream).await;
    assert_eq!(
        initial["data"]["causal_query_views"],
        json!([{ "title": "causal row" }])
    );

    project_item(&fixture.repository, &fixture.bus, 2, "outside filter").await;
    let excluded = next_wire_frame(&mut stream).await;
    assert_eq!(excluded["data"]["causal_query_views"], json!([]));
    let distributed = distributed_envelope(&excluded);
    assert_eq!(distributed["snapshot"]["indexes"][0]["position"], "2");
    let records = distributed["snapshot"]["records"]
        .as_array()
        .expect("pathless live fence");
    assert_eq!(records.len(), 1, "{excluded}");
    assert!(records[0].get("path").is_none(), "{excluded}");
    assert_eq!(records[0]["incarnation"], "1");
    assert_eq!(records[0]["revision"], "2");
    assert_eq!(records[0]["tombstone"], false);
    assert_opaque_token(&records[0]["scopeToken"], "record-revision");
    assert_eq!(
        distributed["snapshot"]["observations"][0]["causationId"],
        "query-protocol-command-2"
    );
}

/// A role no row policy restricts follows its projector's position, so a
/// commit reaches it even when it writes no row the read shows.
pub async fn unrestricted_live_subscription_follows_commits_outside_its_page(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = protocol_fixture_with_retention(db, 10).await;
    project_item_with_id(&repository, &bus, 2, "outside", "outside the page").await;
    let mut stream = engine.execute_stream(
        &user_session(),
        Request::new(
            "subscription { causal_query_views(order_by: [{ title: asc }], limit: 1) { title } }",
        ),
    );
    let root = "causal_query_views";
    let initial = next_wire_frame(&mut stream).await;
    assert_live_frame(&initial, root, "causal row", "2", false);

    delete_item_with_id(&repository, &bus, 3, "outside").await;
    let moved = next_wire_frame(&mut stream).await;
    assert_live_frame(&moved, root, "causal row", "3", false);
}

pub async fn resumed_suffix_coalesces_delete_recreate_and_repeated_upserts(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let mut initial_stream = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut initial_stream).await;
    let cursors = assert_live_frame(&initial, "causal_query_views", "causal row", "1", false);
    drop(initial_stream);

    delete_item(&fixture.repository, &fixture.bus, 2).await;
    recreate_item(&fixture.repository, &fixture.bus, 3, "recreated").await;
    project_item(&fixture.repository, &fixture.bus, 4, "recreated 2").await;
    project_item(&fixture.repository, &fixture.bus, 5, "recreated 3").await;

    let mut resumed_stream = fixture.engine.execute_stream(
        &user_session(),
        request_with_resume(LIVE_SUBSCRIPTION, cursors),
    );
    let resumed = next_wire_frame(&mut resumed_stream).await;
    assert_live_frame(&resumed, "causal_query_views", "recreated 3", "5", false);
    let snapshot = &distributed_envelope(&resumed)["snapshot"];
    let records = snapshot["records"].as_array().expect("coalesced records");
    assert_eq!(records.len(), 1, "{resumed}");
    assert_eq!(records[0]["path"], json!(["causal_query_views", "0"]));
    assert_eq!(records[0]["incarnation"], "2");
    assert_eq!(records[0]["revision"], "3");
    assert_eq!(records[0]["tombstone"], false);

    let observations = snapshot["observations"]
        .as_array()
        .expect("causation observations");
    assert_eq!(observations.len(), 4, "{resumed}");
    assert_eq!(
        observations
            .iter()
            .map(|observation| observation["causationId"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec![
            "query-protocol-command-2",
            "query-protocol-command-3",
            "query-protocol-command-4",
            "query-protocol-command-5",
        ]
    );
}

/// What a frame replays tells how its subscriber got there. Reading again
/// from there is no news; the next commit is, and replays only itself.
pub async fn a_replay_is_told_once(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = protocol_fixture_with_retention(db, 10).await;
    let title = "causal row";
    project_item_with_id(&repository, &bus, 2, "other", "another row").await;
    let first_row =
        "subscription { causal_query_views(order_by: [{ title: desc }], limit: 1) { title } }";
    let mut stream = engine.execute_stream(&user_session(), Request::new(first_row));
    let initial = next_wire_frame(&mut stream).await;
    let cursors = assert_live_frame(&initial, "causal_query_views", title, "2", false);
    drop(stream);
    delete_item_with_id(&repository, &bus, 3, "other").await;

    let mut stream =
        engine.execute_stream(&user_session(), request_with_resume(first_row, cursors));
    let replayed = |frame: &Value| {
        let snapshot = &distributed_envelope(frame)["snapshot"];
        let count = |evidence: &str| snapshot[evidence].as_array().map(Vec::len);
        (count("records"), count("observations"))
    };
    let resumed = next_wire_frame(&mut stream).await;
    assert_live_frame(&resumed, "causal_query_views", title, "3", false);
    // The row shown, and the tombstone of the one deleted.
    assert_eq!(replayed(&resumed), (Some(2), Some(1)), "{resumed}");

    repository.publish_read_model_change(ReadModelChange::new(["causal_query_views"]));
    let extra = tokio::time::timeout(Duration::from_millis(350), stream.next()).await;
    assert!(extra.is_err(), "nothing was committed, and got {extra:?}");

    project_item_with_id(&repository, &bus, 4, "third", "a third row").await;
    let moved = next_wire_frame(&mut stream).await;
    assert_live_frame(&moved, "causal_query_views", title, "4", false);
    assert_eq!(replayed(&moved), (Some(2), Some(1)), "{moved}");
}

/// An engine that executes one statement at a time, so that the reads of a
/// document that start while it does are the next one together. A `guest` may
/// not see `LegacyQueryView`.
fn engine_that_reads_together(repository: &Db, projector: SurfaceProjector) -> GraphqlEngine {
    GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user", "guest"])
        .model::<CausalQueryView>(
            ModelPermissions::new()
                .grant("user", read().all_columns())
                .grant("guest", read().all_columns()),
        )
        .model::<LegacyQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector])
        .change_stream(repository.read_model_changes())
        .live_concurrency(1)
        .build()
        .expect("engine of two roles")
}

/// Each client that connects again left at a position of its own, and is told
/// what came after it.
pub async fn resumes_read_together_each_replay_what_they_missed(db: Db) {
    const CLIENTS: u64 = 6;
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 10).await;
    let engine = engine_that_reads_together(&repository, projector());
    let title = |position: u64| match position {
        1 => "causal row".to_string(),
        _ => format!("title {position}"),
    };
    let subscribe = |client: u64, cursors: Value| {
        let request = json!({
            "query": "subscription($not: String!) {
                causal_query_views(where: { title: { _neq: $not } }) { title }
            }",
            "variables": { "not": format!("client {client}") },
            "extensions": { "distributed": { "resume": { "cursors": cursors } } },
        });
        engine.execute_stream(&user_session(), serde_json::from_value(request).unwrap())
    };
    let mut left = Vec::new();
    for position in 1..=CLIENTS {
        let mut stream = subscribe(position, json!([]));
        let frame = next_wire_frame(&mut stream).await;
        let live = &distributed_envelope(&frame)["live"];
        assert_eq!(live["cursors"][0]["position"], position.to_string());
        left.push(live["cursors"].clone());
        drop(stream);
        let next = position + 1;
        project_item(&repository, &bus, next, &title(next)).await;
    }

    let streams = left.into_iter().zip(1..);
    let mut streams: Vec<_> = streams.map(|(at, client)| subscribe(client, at)).collect();
    let frames = join_all(streams.iter_mut().map(next_wire_frame)).await;
    let newest = CLIENTS + 1;
    for (frame, position) in frames.iter().zip(1..) {
        let (root, at) = ("causal_query_views", newest.to_string());
        assert_live_frame(frame, root, &title(newest), &at, false);
        let observations = &distributed_envelope(frame)["snapshot"]["observations"];
        let causes = observations.as_array().unwrap().iter();
        let causes: Vec<_> = causes.map(|change| &change["causationId"]).collect();
        let missed = position + 1..=newest;
        let missed: Vec<_> = missed
            .map(|sequence| json!(format!("query-protocol-command-{sequence}")))
            .collect();
        assert_eq!(causes, missed.iter().collect::<Vec<_>>(), "{frame}");
    }
}

/// The reads of two roles are the same SQL. The one that may not see every
/// model of the projector learns no position, whoever is read with it.
pub async fn roles_read_together_each_get_the_evidence_of_their_own_surface(db: Db) {
    let fixture = protocol_fixture_before_the_first_write(db, 1).await;
    let both = projector().models(["CausalQueryView", "LegacyQueryView"]);
    let engine = engine_that_reads_together(&fixture.repository, both);
    let subscribe = |role| {
        let mut session = Session::new();
        session.set(ROLE_KEY, role);
        engine.execute_stream(&session, Request::new(LIVE_SUBSCRIPTION))
    };
    for [one, other] in [["user", "guest"], ["guest", "user"]] {
        let roles = [one, one, other, one, other, one];
        let mut streams = roles.map(subscribe);
        let frames = join_all(streams.iter_mut().map(next_wire_frame)).await;
        for (role, frame) in roles.iter().zip(frames) {
            let live = &distributed_envelope(&frame)["live"];
            let (mode, cursors) = match *role {
                "user" => ("resumable", 1),
                _ => ("snapshot", 0),
            };
            assert_eq!(live["mode"], mode, "{role}: {frame}");
            assert_eq!(live["cursors"].as_array().map(Vec::len), Some(cursors));
        }
    }
}

pub async fn multi_root_causal_query_fails_before_merging_independent_snapshots(db: Db) {
    // `_db` holds the Postgres test schema the engine reads from.
    let ProtocolFixture {
        engine,
        repository: _db,
        ..
    } = protocol_fixture_with_rows(db).await;
    let response = engine
        .execute(
            &user_session(),
            Request::new(
                "query InvalidAtomicity { first: causal_query_views { title } second: causal_query_views { title } }",
            ),
        )
        .await;
    assert!(response.is_err(), "multi-root query unexpectedly succeeded");
    assert_eq!(response.errors.len(), 1);
    assert!(
        response.errors[0].message.contains("one read root"),
        "unexpected fail-closed diagnostic: {:?}",
        response.errors
    );
    assert!(
        !response.extensions.contains_key("distributed"),
        "a rejected multi-root operation must not advertise a fabricated atomic snapshot"
    );
}

pub async fn row_filtered_surface_never_exposes_partition_wide_live_activity(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let engine = GraphqlEngine::builder(fixture.repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<CausalQueryView>(
            ModelPermissions::new().grant("user", read().all_columns().rows(col("id").eq(ROW_ID))),
        )
        .client_projectors([projector()])
        .change_stream(fixture.repository.read_model_changes())
        .build()
        .expect("row-filtered query protocol engine");
    let mut stream = engine.execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let initial = next_wire_frame(&mut stream).await;
    assert_eq!(
        initial["data"]["causal_query_views"],
        json!([{ "title": "causal row" }])
    );
    let envelope = distributed_envelope(&initial);
    assert_eq!(envelope["snapshot"]["recordsComplete"], true, "{initial}");
    assert_eq!(
        envelope["snapshot"]["indexesComparable"], false,
        "{initial}"
    );
    assert_eq!(envelope["snapshot"]["indexes"], json!([]), "{initial}");
    assert_eq!(envelope["snapshot"]["observations"], json!([]));
    let records = envelope["snapshot"]["records"]
        .as_array()
        .expect("authorized row record evidence");
    assert_eq!(records.len(), 1, "{initial}");
    assert_eq!(
        records[0]["path"],
        json!(["causal_query_views", "0"]),
        "{initial}"
    );
    assert_eq!(records[0]["model"], "CausalQueryView");
    assert_eq!(records[0]["tombstone"], false);
    assert_opaque_token(&records[0]["scopeToken"], "record-revision");
    assert_eq!(envelope["live"]["mode"], "snapshot", "{initial}");
    assert_eq!(envelope["live"]["reset"], true, "{initial}");
    assert_eq!(envelope["live"]["cursors"], json!([]), "{initial}");

    project_item_with_id(
        &fixture.repository,
        &fixture.bus,
        2,
        "other-principal-private-row",
        "denied row",
    )
    .await;
    assert!(
        tokio::time::timeout(Duration::from_millis(350), stream.next())
            .await
            .is_err(),
        "a denied-row commit must not leak a cursor, causation, tombstone, or activity frame"
    );

    delete_item_with_id(
        &fixture.repository,
        &fixture.bus,
        3,
        "other-principal-private-row",
    )
    .await;
    assert!(
        tokio::time::timeout(Duration::from_millis(350), stream.next())
            .await
            .is_err(),
        "a denied-row deletion must not leak activity or a tombstone"
    );
    project_item(&fixture.repository, &fixture.bus, 4, "visible change").await;
    let changed = next_wire_frame(&mut stream).await;
    assert_eq!(
        changed["data"]["causal_query_views"],
        json!([{ "title": "visible change" }])
    );
    let metadata = distributed_envelope(&changed);
    assert_eq!(
        metadata["live"],
        json!({"mode":"snapshot","reset":true,"cursors":[]})
    );
    assert_eq!(metadata["snapshot"]["indexes"], json!([]));
    assert_eq!(metadata["snapshot"]["observations"], json!([]));

    drop(stream);
    let mut stream = engine.execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let reconnected = next_wire_frame(&mut stream).await;
    assert_eq!(reconnected["data"], changed["data"]);
    assert_eq!(distributed_envelope(&reconnected)["live"], metadata["live"]);

    delete_item(&fixture.repository, &fixture.bus, 5).await;
    let deleted = next_wire_frame(&mut stream).await;
    assert_eq!(deleted["data"]["causal_query_views"], json!([]));
    let metadata = distributed_envelope(&deleted);
    assert_eq!(
        metadata["live"],
        json!({"mode":"snapshot","reset":true,"cursors":[]})
    );
    assert_eq!(metadata["snapshot"]["records"], json!([]));
    assert_eq!(metadata["snapshot"]["observations"], json!([]));
}

async fn query_over_http_and_graphql_ws(
    address: std::net::SocketAddr,
    document: &str,
    identity: Option<(&str, &str)>,
) -> (Value, Value) {
    let mut http_request = reqwest::Client::new()
        .post(format!("http://{address}/graphql"))
        .json(&json!({ "query": document }));
    if let Some((user, role)) = identity {
        http_request = http_request
            .header("x-user-id", user)
            .header("x-roles", role);
    }
    let http = http_request
        .send()
        .await
        .expect("HTTP query response")
        .json()
        .await
        .expect("HTTP query JSON");

    let mut request = format!("ws://{address}/graphql/ws")
        .into_client_request()
        .expect("GraphQL WS request");
    request.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        "graphql-transport-ws"
            .parse()
            .expect("GraphQL WS protocol header"),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("GraphQL WS connect");
    let init_payload = identity
        .map(|(user, role)| json!({ "x-user-id": user, "x-roles": role }))
        .unwrap_or_else(|| json!({}));
    socket
        .send(WsMessage::Text(
            json!({ "type": "connection_init", "payload": init_payload })
                .to_string()
                .into(),
        ))
        .await
        .expect("GraphQL WS init");
    let acknowledgement = socket
        .next()
        .await
        .expect("GraphQL WS acknowledgement")
        .expect("valid GraphQL WS acknowledgement");
    assert_eq!(
        serde_json::from_str::<Value>(acknowledgement.to_text().unwrap()).unwrap(),
        json!({ "type": "connection_ack" })
    );
    socket
        .send(WsMessage::Text(
            json!({
                "id": "query-1",
                "type": "subscribe",
                "payload": { "query": document }
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("GraphQL WS query");
    let next = socket
        .next()
        .await
        .expect("GraphQL WS next frame")
        .expect("valid GraphQL WS next frame");
    let next: Value = serde_json::from_str(next.to_text().unwrap()).unwrap();
    assert_eq!(next["type"], "next", "{next}");
    (http, next["payload"].clone())
}

#[derive(Clone, Copy)]
enum QueryGatewayMode {
    Direct,
    #[cfg(feature = "gateway-graphql-native")]
    Embedded,
    #[cfg(feature = "gateway-graphql-native")]
    Remote,
}

pub async fn http_and_graphql_ws_serialize_the_same_query_revision_envelope(db: Db) {
    exercise_query_transport(db, QueryGatewayMode::Direct).await;
}

#[cfg(feature = "gateway-graphql-native")]
pub async fn gateway_embedded_query_revision_parity(db: Db) {
    exercise_query_transport(db, QueryGatewayMode::Embedded).await;
}

#[cfg(feature = "gateway-graphql-native")]
pub async fn gateway_remote_query_revision_parity(db: Db) {
    exercise_query_transport(db, QueryGatewayMode::Remote).await;
}

async fn exercise_query_transport(db: Db, mode: QueryGatewayMode) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let builder = GraphqlEngine::builder(fixture.repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .anonymous_role("user")
        .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector()])
        .change_stream(fixture.repository.read_model_changes());
    #[cfg(feature = "gateway-graphql-native")]
    let builder = match mode {
        QueryGatewayMode::Direct => builder,
        _ => builder.identity(distributed::graphql::IdentityConfig::oidc_bearer(
            distributed::graphql::OidcConfig::new("http://local-fixture.invalid", "query-api")
                .require_auth(false),
        )),
    };
    let engine = builder.build().expect("query transport parity engine");
    let service = Arc::new(
        Service::new()
            .named(SERVICE_ID)
            .try_with_graphql(engine)
            .expect("query transport parity service"),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("query transport listener");
    let address = listener.local_addr().expect("query transport address");
    #[allow(unused_mut)]
    let mut upstream = None::<tokio::task::JoinHandle<()>>;
    let router = match mode {
        QueryGatewayMode::Direct => distributed::microsvc::router(service),
        #[cfg(feature = "gateway-graphql-native")]
        mode => {
            use distributed::gateway::{native::*, *};
            let caps = GraphqlCapabilities {
                commands: false,
                queries: true,
                live: true,
            };
            let (executor, binding) = match mode {
                QueryGatewayMode::Embedded => (
                    GraphqlExecutor::Embedded,
                    GraphqlBinding::Embedded(
                        EmbeddedGraphql::new(service.graphql_engine().unwrap(), None, caps)
                            .unwrap(),
                    ),
                ),
                QueryGatewayMode::Remote => {
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let origin = format!("http://{}", listener.local_addr().unwrap());
                    upstream = Some(tokio::spawn(async move {
                        axum::serve(listener, distributed::microsvc::router(service))
                            .await
                            .unwrap()
                    }));
                    (
                        GraphqlExecutor::Remote { origin },
                        GraphqlBinding::Remote(RemoteGraphql::default()),
                    )
                }
                QueryGatewayMode::Direct => unreachable!(),
            };
            let config = GatewayConfig {
                bindings: vec![Binding::new(
                    "graphql",
                    BindingKind::Graphql {
                        executor,
                        capabilities: caps,
                        delivery: DeliveryCapabilities::default(),
                        schema_extensions: vec![],
                    },
                )],
                routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "graphql")],
            }
            .build()
            .unwrap();
            NativeGateway::new(
                config,
                NativeOptions::new(format!("http://{address}")),
                [("graphql".into(), NativeBinding::Graphql(binding))],
                NativeAuth::anonymous(),
            )
            .unwrap()
            .router()
        }
    };
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("query transport server");
    });

    let document = "query QueryTransportParity { causal_query_views { title } }";
    for (case, identity) in [
        ("anonymous", None),
        ("explicit dev identity", Some(("demo", "user"))),
    ] {
        let (http, websocket) = query_over_http_and_graphql_ws(address, document, identity).await;
        assert_eq!(http["data"], websocket["data"], "{case}");
        assert_eq!(
            distributed_envelope(&http),
            distributed_envelope(&websocket),
            "{case}: HTTP and GraphQL-WS must preserve one canonical query/revision envelope"
        );
    }
    // Exercise committed projection changes through the actual socket path,
    // including redundant invalidation and immutable per-frame causal metadata.
    let mut request = format!("ws://{address}/graphql/ws")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        "graphql-transport-ws".parse().unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
        .send(WsMessage::Text(
            json!({"type":"connection_init"}).to_string().into(),
        ))
        .await
        .unwrap();
    let ack = socket.next().await.unwrap().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(ack.to_text().unwrap()).unwrap()["type"],
        "connection_ack"
    );
    socket
        .send(WsMessage::Text(
            json!({"id":"live-proof", "type":"subscribe", "payload":{"query":LIVE_SUBSCRIPTION}})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    // The server pings a quiet socket every third of its idle timeout, which a
    // slow run of this test reaches. A ping is no frame.
    async fn text<S>(socket: &mut S) -> String
    where
        S: futures_util::Stream<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>>
            + Unpin,
    {
        loop {
            if let WsMessage::Text(text) = socket.next().await.unwrap().unwrap() {
                return text.to_string();
            }
        }
    }
    let mut frames = Vec::new();
    for position in 1..=3 {
        if position > 1 {
            project_item(
                &fixture.repository,
                &fixture.bus,
                position,
                &format!("causal row {position}"),
            )
            .await;
        }
        let frame = tokio::time::timeout(HUNG, text(&mut socket)).await.unwrap();
        let frame: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(frame["id"], "live-proof");
        assert_eq!(frame["type"], "next");
        let title = if position == 1 {
            "causal row".into()
        } else {
            format!("causal row {position}")
        };
        assert_live_frame(
            &frame["payload"],
            "causal_query_views",
            &title,
            &position.to_string(),
            false,
        );
        if position > 1 {
            assert_eq!(
                distributed_envelope(&frame["payload"])["snapshot"]["observations"][0]
                    ["causationId"],
                format!("query-protocol-command-{position}")
            );
        }
        frames.push(frame["payload"].clone());
        fixture.repository.publish_read_model_change(
            distributed::read_model::ReadModelChange::new(["causal_query_views"]),
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(350), text(&mut socket))
                .await
                .is_err(),
            "nothing was committed since position {position}"
        );
    }
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(
            distributed_envelope(frame)["snapshot"]["indexes"][0]["position"],
            (i + 1).to_string()
        );
    }
    socket.close(None).await.unwrap();
    server.abort();
    if let Some(upstream) = upstream {
        upstream.abort();
    }
}

pub async fn unowned_legacy_query_is_explicitly_incomplete_and_still_strips_keys(db: Db) {
    // `_db` holds the Postgres test schema the engine reads from.
    let ProtocolFixture {
        engine,
        repository: _db,
        ..
    } = protocol_fixture_with_rows(db).await;
    let response = wire_response(
        engine
            .execute(
                &user_session(),
                Request::new("query LegacyFallback { legacyAlias: legacy_query_views { title } }"),
            )
            .await,
    );

    assert_eq!(
        response["data"],
        json!({ "legacyAlias": [{ "title": "legacy row" }] })
    );
    let serialized = response.to_string();
    assert!(!serialized.contains(HIDDEN_ALIAS_PREFIX), "{response}");
    assert!(
        !serialized.contains(LEGACY_ROW_ID),
        "unowned primary key leaked through fallback metadata: {response}"
    );

    let snapshot = &distributed_envelope(&response)["snapshot"];
    assert_eq!(snapshot["recordsComplete"], false);
    assert_eq!(snapshot["indexesComparable"], false);
    assert_eq!(snapshot["records"], json!([]));
    assert_eq!(snapshot["indexes"], json!([]));
    assert_eq!(snapshot["observations"], json!([]));
    assert_opaque_token(&snapshot["scopeToken"], "query-snapshot");
}

#[cfg(feature = "gateway")]
pub async fn freshness_context_binds_origin_and_rejects_unproven_minima(db: Db) {
    use distributed::gateway::delivery::{FreshnessContext, Minimum};
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let document = "query ReadFreshness { causal_query_views { title } }";
    let request = || Request::new(document);
    let identity = fixture
        .engine
        .delivery_identity(&user_session(), &request())
        .unwrap();
    let mut context = FreshnessContext::parse(&json!({
        "version":1, "schemaHash":identity.schema_hash, "protocolHash":identity.protocol_hash,
        "authorizationGeneration":identity.authorization_generation, "cacheScope":identity.cache_scope,
        "pending":[{"complete":true,"models":["CausalQueryView"],"relationships":[]}], "minimum":[]
    })).unwrap();
    let with_context = |context: &FreshnessContext| {
        let mut request = request();
        request.extensions.insert(
            "gatewayFreshness".into(),
            async_graphql::Value::from_json(serde_json::to_value(context).unwrap()).unwrap(),
        );
        request
    };
    let before = wire_response(
        fixture
            .engine
            .execute(&user_session(), with_context(&context))
            .await,
    );
    assert_eq!(
        before["data"]["causal_query_views"][0]["title"],
        "causal row"
    );
    assert_eq!(
        distributed_envelope(&before)["snapshot"]["observations"],
        json!([])
    );
    project_item(&fixture.repository, &fixture.bus, 2, "committed").await;
    let after = wire_response(
        fixture
            .engine
            .execute(&user_session(), with_context(&context))
            .await,
    );
    let index = &distributed_envelope(&after)["snapshot"]["indexes"][0];
    context
        .observe([Minimum::Index {
            projection: index["projection"].as_str().unwrap().into(),
            scope_token: index["scopeToken"].as_str().unwrap().into(),
            position: "2".into(),
        }])
        .unwrap();
    context.pending.clear();
    assert_eq!(
        wire_response(
            fixture
                .engine
                .execute(&user_session(), with_context(&context))
                .await
        )["data"]["causal_query_views"][0]["title"],
        "committed"
    );
    let mut future = context.clone();
    if let Minimum::Index { position, .. } = &mut future.minimum[0] {
        *position = "999".into();
    }
    let rejected = serde_json::to_value(
        fixture
            .engine
            .execute(&user_session(), with_context(&future))
            .await,
    )
    .unwrap();
    assert_eq!(
        rejected["errors"][0]["extensions"]["code"],
        "FRESHNESS_PENDING"
    );
    assert!(rejected["data"].is_null());
    let mut forged = context;
    forged.cache_scope = "another-subject".into();
    assert_eq!(
        serde_json::to_value(
            fixture
                .engine
                .execute(&user_session(), with_context(&forged))
                .await
        )
        .unwrap()["errors"][0]["extensions"]["code"],
        "FRESHNESS_SCOPE_CHANGED"
    );
}

#[cfg(feature = "gateway")]
pub async fn gateway_validator_tracks_projection_commit_in_the_result_snapshot(db: Db) {
    use distributed::graphql::delivery::GatewayVersionStore;
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let pool = fixture.repository.graphql_pool();
    let store =
        GatewayVersionStore::install(&pool, "query-protocol-cache", ["causal_query_views".into()])
            .await
            .unwrap();
    let engine = GraphqlEngine::builder(fixture.repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .anonymous_role("user")
        .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector()])
        .gateway_versions(store.clone())
        .build()
        .unwrap();
    let request = |action: &str| {
        let mut request = Request::new("query CachedRows { causal_query_views { title } }");
        request.extensions.insert(
            "gatewayDelivery".into(),
            async_graphql::Value::from_json(json!({"action":action})).unwrap(),
        );
        request
    };
    let validate = wire_response(engine.execute(&user_session(), request("validate")).await);
    assert_eq!(
        validate["extensions"]["gatewayDelivery"]["eligible"], true,
        "{validate}"
    );
    let validator = validate["extensions"]["gatewayDelivery"]["admission"]["validator"].clone();
    let first = wire_response(engine.execute(&user_session(), request("snapshot")).await);
    assert_eq!(
        first["extensions"]["gatewayDelivery"]["validator"], validator,
        "{first}"
    );
    assert_eq!(
        first["data"]["causal_query_views"][0]["title"],
        "causal row"
    );
    project_item(&fixture.repository, &fixture.bus, 2, "changed").await;
    let validate = wire_response(engine.execute(&user_session(), request("validate")).await);
    assert_ne!(
        validate["extensions"]["gatewayDelivery"]["admission"]["validator"],
        validator
    );
    let second = wire_response(engine.execute(&user_session(), request("snapshot")).await);
    assert_eq!(
        second["extensions"]["gatewayDelivery"]["validator"],
        validate["extensions"]["gatewayDelivery"]["admission"]["validator"]
    );
    assert_eq!(second["data"]["causal_query_views"][0]["title"], "changed");
    assert_eq!(
        distributed_envelope(&second)["snapshot"]["indexes"][0]["position"],
        "2"
    );
    store.rotate_epoch(&pool).await.unwrap();
    let next_epoch = wire_response(engine.execute(&user_session(), request("validate")).await);
    assert_ne!(
        next_epoch["extensions"]["gatewayDelivery"]["admission"]["validator"],
        second["extensions"]["gatewayDelivery"]["validator"]
    );
    // A failed write transaction cannot advance the cache dependency version.
    fixture
        .repository
        .execute_rolled_back("UPDATE causal_query_views SET title='rolled back'")
        .await;
    let rolled_back = wire_response(engine.execute(&user_session(), request("validate")).await);
    assert_eq!(
        rolled_back["extensions"]["gatewayDelivery"]["admission"]["validator"],
        next_epoch["extensions"]["gatewayDelivery"]["admission"]["validator"]
    );
}

#[cfg(feature = "gateway-graphql-native")]
pub async fn native_snapshot_cache_revalidates_each_consumer_without_result_sql(db: Db) {
    use axum::{routing::post, Router};
    use distributed::gateway::{delivery::SnapshotLimits, native::*, *};
    use distributed::graphql::delivery::GatewayVersionStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tower::ServiceExt;
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let pool = fixture.repository.graphql_pool();
    let store = GatewayVersionStore::install(&pool, "native-cache", ["causal_query_views".into()])
        .await
        .unwrap();
    let engine = Arc::new(
        GraphqlEngine::builder(fixture.repository.pool())
            .identity(IdentityConfig::dev_headers())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["user"])
            .anonymous_role("user")
            .subscriptions(false)
            .model::<CausalQueryView>(
                ModelPermissions::new().grant("user", read().all_columns().aggregations()),
            )
            .client_projectors([projector()])
            .gateway_versions(store.clone())
            .build()
            .unwrap(),
    );
    let revoked = Arc::new(AtomicBool::new(false));
    let origin = {
        let engine = engine.clone();
        let revoked = revoked.clone();
        Router::new().route(
            "/graphql",
            post(move |axum::Json(value): axum::Json<serde_json::Value>| {
                let engine = engine.clone();
                let revoked = revoked.clone();
                async move {
                    if revoked.load(Ordering::SeqCst) {
                        return (
                            axum::http::StatusCode::UNAUTHORIZED,
                            axum::Json(json!({"error":"denied"})),
                        );
                    }
                    let request: Request = serde_json::from_value(value).unwrap();
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(
                            serde_json::to_value(engine.execute(&user_session(), request).await)
                                .unwrap(),
                        ),
                    )
                }
            }),
        )
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_url = format!("http://{}", listener.local_addr().unwrap());
    let origin_task = tokio::spawn(async move { axum::serve(listener, origin).await.unwrap() });
    struct Stop(tokio::task::JoinHandle<()>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _origin = Stop(origin_task);
    for remote in [false, true] {
        let caps = GraphqlCapabilities {
            queries: true,
            ..Default::default()
        };
        let executor = if remote {
            GraphqlExecutor::Remote {
                origin: origin_url.clone(),
            }
        } else {
            GraphqlExecutor::Embedded
        };
        let binding = if remote {
            GraphqlBinding::Remote(RemoteGraphql {
                live_path: None,
                ..Default::default()
            })
        } else {
            GraphqlBinding::Embedded(EmbeddedGraphql::new(engine.clone(), None, caps).unwrap())
        };
        let delivery = Arc::new(NativeDelivery::snapshots(SnapshotLimits::default()).unwrap());
        let config = GatewayConfig {
            bindings: vec![Binding::new(
                "api",
                BindingKind::Graphql {
                    executor,
                    capabilities: caps,
                    delivery: DeliveryCapabilities {
                        snapshots: true,
                        ..Default::default()
                    },
                    schema_extensions: vec![],
                },
            )],
            routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "api")],
        }
        .build()
        .unwrap();
        let gateway = NativeGateway::new(
            config,
            NativeOptions::new("http://public.invalid"),
            [(
                "api".into(),
                NativeBinding::GraphqlWithDelivery(binding, delivery.clone()),
            )],
            NativeAuth::anonymous(),
        )
        .unwrap()
        .router();
        let run = |document: &str| {
            let gateway = gateway.clone();
            let body = serde_json::to_vec(&json!({"query": document})).unwrap();
            async move {
                let response = gateway
                    .oneshot(
                        axum::http::Request::post("/graphql")
                            .header("content-type", "application/json")
                            .body(axum::body::Body::from(body))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
                    .await
                    .unwrap();
                (
                    status,
                    serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
                )
            }
        };
        let document = "query Cache { causal_query_views { title } }";
        let before = store.metrics();
        let (status, first) = run(document).await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert!(first.get("errors").is_none(), "{first}");
        assert!(
            first["extensions"]["gatewayDelivery"]["validator"].is_string(),
            "{first}"
        );
        let filled = store.metrics();
        assert_eq!(filled.result_executions, before.result_executions + 1);
        assert_eq!(filled.validations, before.validations + 2);
        for _ in 0..5 {
            assert_eq!(run(document).await.1, first);
        }
        let hit = store.metrics();
        assert_eq!(
            hit.result_executions, filled.result_executions,
            "cache hit ran result SQL"
        );
        assert_eq!(
            hit.validations,
            filled.validations + 5,
            "each consumer needs fresh origin admission"
        );
        // No invalidation feed is connected: transactional dependency validation
        // must still discover a supported external SQL producer's update.
        fixture
            .repository
            .execute("UPDATE causal_query_views SET title=title || '-external'")
            .await;
        let changed = run(document).await.1;
        assert_ne!(changed["data"], first["data"]);
        assert_eq!(store.metrics().result_executions, hit.result_executions + 1);
        assert_eq!(run(document).await.1, changed);
        delivery.invalidate_all();
        assert_eq!(run(document).await.1, changed);
        assert_eq!(store.metrics().result_executions, hit.result_executions + 2);
        if remote {
            revoked.store(true, Ordering::SeqCst);
            assert_eq!(
                run(document).await.0,
                axum::http::StatusCode::UNAUTHORIZED,
                "no private stale-on-auth-error"
            );
            assert_eq!(store.metrics().result_executions, hit.result_executions + 2);
            revoked.store(false, Ordering::SeqCst);
        }
        // A projection can advance evidence while leaving selected data equal.
        let title = changed["data"]["causal_query_views"][0]["title"]
            .as_str()
            .unwrap();
        project_item(
            &fixture.repository,
            &fixture.bus,
            if remote { 3 } else { 2 },
            title,
        )
        .await;
        let proof_only = run(document).await.1;
        assert_eq!(proof_only["data"], changed["data"]);
        assert_ne!(
            proof_only["extensions"]["gatewayDelivery"]["validator"],
            changed["extensions"]["gatewayDelivery"]["validator"]
        );
        let filtered =
            "query Filtered { causal_query_views(where: {title: {_eq: \"matching\"}}) { title } }";
        let count = "query Count { causal_query_views_aggregate(where: {title: {_eq: \"matching\"}}) { aggregate { count } } }";
        assert_eq!(
            run(filtered).await.1["data"]["causal_query_views"],
            json!([])
        );
        let empty_count = run(count).await.1;
        assert!(empty_count.get("errors").is_none(), "{empty_count}");
        assert_eq!(
            empty_count["data"]["causal_query_views_aggregate"]["aggregate"]["count"],
            0
        );
        let filled = store.metrics();
        run(filtered).await;
        run(count).await;
        assert_eq!(store.metrics().result_executions, filled.result_executions);
        fixture
            .repository
            .execute("UPDATE causal_query_views SET title='matching'")
            .await;
        assert_eq!(
            run(filtered).await.1["data"]["causal_query_views"][0]["title"],
            "matching"
        );
        assert_eq!(
            run(count).await.1["data"]["causal_query_views_aggregate"]["aggregate"]["count"],
            1
        );
    }
}

#[cfg(feature = "gateway-graphql-native")]
pub async fn hundred_reads_one_execution_with_cache_disabled(db: Db) {
    use axum::{routing::post, Router};
    use distributed::gateway::{delivery::FlightLimits, native::*, *};
    use distributed::graphql::delivery::GatewayVersionStore;
    use tower::ServiceExt;
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let store = GatewayVersionStore::install(
        &fixture.repository.graphql_pool(),
        "flight-test",
        ["causal_query_views".into()],
    )
    .await
    .unwrap();
    let engine = Arc::new(
        GraphqlEngine::builder(fixture.repository.pool())
            .identity(IdentityConfig::dev_headers())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["user"])
            .anonymous_role("user")
            .subscriptions(false)
            .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
            .client_projectors([projector()])
            .gateway_versions(store.clone())
            .statement_timeout(HUNG)
            .build()
            .unwrap(),
    );
    let protocol_hash = engine
        .delivery_identity(
            &user_session(),
            &Request::new("query Coalesced { causal_query_views { title } }"),
        )
        .unwrap()
        .protocol_hash;
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let handler_gate = gate.clone();
    let origin = Router::new().route(
        "/graphql",
        post(move |axum::Json(value): axum::Json<serde_json::Value>| {
            let engine = engine.clone();
            let gate = handler_gate.clone();
            async move {
                if value["extensions"]["gatewayDelivery"]["action"] == "snapshot" {
                    gate.acquire().await.unwrap().forget();
                }
                let request = serde_json::from_value::<Request>(value).unwrap();
                let mut answer =
                    serde_json::to_value(engine.execute(&user_session(), request).await).unwrap();
                // The first consumer is held until the last has joined, which
                // may outlast the 30 s for which an origin admits a session.
                if let Some(expiry) =
                    answer.pointer_mut("/extensions/gatewayDelivery/admission/expiresAt")
                {
                    *expiry = json!(u64::MAX);
                }
                axum::Json(answer)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_url = format!("http://{}", listener.local_addr().unwrap());
    struct Stop(tokio::task::JoinHandle<()>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _server = Stop(tokio::spawn(async move {
        axum::serve(listener, origin).await.unwrap()
    }));
    let limits = FlightLimits {
        deadline_ms: HUNG.as_millis() as u64,
        ..Default::default()
    };
    let delivery = Arc::new(NativeDelivery::coalescing(limits).unwrap());
    let config = GatewayConfig {
        bindings: vec![Binding::new(
            "api",
            BindingKind::Graphql {
                executor: GraphqlExecutor::Remote { origin: origin_url },
                capabilities: GraphqlCapabilities {
                    queries: true,
                    ..Default::default()
                },
                delivery: DeliveryCapabilities {
                    coalescing: true,
                    ..Default::default()
                },
                schema_extensions: vec![],
            },
        )],
        routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "api")],
    }
    .build()
    .unwrap();
    let router = NativeGateway::new(
        config,
        patient_gateway(),
        [(
            "api".into(),
            NativeBinding::GraphqlWithDelivery(
                GraphqlBinding::Remote(RemoteGraphql {
                    live_path: None,
                    ..Default::default()
                }),
                delivery.clone(),
            ),
        )],
        NativeAuth::anonymous(),
    )
    .unwrap()
    .router();
    let document = "query Coalesced { causal_query_views { title } }";
    let spawn = |extension: Option<serde_json::Value>| {
        let router = router.clone();
        let mut request = json!({"query":document});
        if let Some(extension) = extension {
            request["extensions"] = json!({"gatewayFreshness":extension});
        }
        tokio::spawn(async move {
            let response = router
                .oneshot(
                    axum::http::Request::post("/graphql")
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(request.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
                .await
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
        })
    };
    let wait = |groups, consumers| {
        reaches(
            "all consumers admitted and joined before releasing result execution",
            || delivery.flight_counts(),
            (groups, consumers),
        )
    };
    // Ten at a time: each admission queues for the origin's one SQLite
    // connection, and the pool refuses whoever waits 30 s for it.
    let mut consumers = Vec::new();
    while consumers.len() < 100 {
        consumers.extend((0..10).map(|_| spawn(None)));
        wait(1, consumers.len()).await;
    }
    assert_eq!(store.metrics().validations, 100);
    assert_eq!(store.metrics().result_executions, 0);
    gate.add_permits(1);
    let first = consumers.pop().unwrap().await.unwrap();
    assert!(first.get("errors").is_none(), "{first}");
    for consumer in consumers {
        assert_eq!(consumer.await.unwrap(), first);
    }
    assert_eq!(
        store.metrics().result_executions,
        1,
        "100 overlapping consumers must execute result SQL exactly once"
    );
    assert_eq!(delivery.flight_counts(), (0, 0));
    // Cache is disabled: a subsequent nonoverlapping request executes again.
    let next = spawn(None);
    wait(1, 1).await;
    gate.add_permits(1);
    assert_eq!(next.await.unwrap(), first);
    assert_eq!(store.metrics().result_executions, 2);
    // One consumer can cancel without aborting the other's execution.
    let cancelled = spawn(None);
    let survivor = spawn(None);
    wait(1, 2).await;
    cancelled.abort();
    let _ = cancelled.await;
    wait(1, 1).await;
    gate.add_permits(1);
    assert_eq!(survivor.await.unwrap(), first);
    assert_eq!(store.metrics().result_executions, 3);
    // A stronger floor must not join a flight admitted without that floor.
    let protocol = &first["extensions"]["distributed"];
    let index = &protocol["snapshot"]["indexes"][0];
    let context = json!({"version":1,"schemaHash":protocol["schemaHash"],"protocolHash":protocol_hash,
        "authorizationGeneration":protocol["authorizationGeneration"],"cacheScope":protocol["cacheScope"],"pending":[],
        "minimum":[{"kind":"index","projection":index["projection"],"scopeToken":index["scopeToken"],"position":"1"}]});
    let old = spawn(None);
    wait(1, 1).await;
    let stronger = spawn(Some(context));
    wait(2, 2).await;
    gate.add_permits(2);
    assert_eq!(old.await.unwrap(), first);
    let strong = stronger.await.unwrap();
    assert!(strong.get("errors").is_none(), "{strong}");
    assert_eq!(store.metrics().result_executions, 5);
    assert_eq!(delivery.flight_counts(), (0, 0));
}

/// Sharing is invisible: a request the gateway cannot share runs alone and
/// gets exactly what it gets with delivery off. A stale client freshness
/// context is answered by the origin for this caller alone, whether the
/// origin refuses it at validation or admits it without checking it; a full
/// registry runs the request alone instead of failing it.
#[cfg(feature = "gateway-graphql-native")]
pub async fn native_delivery_runs_alone_whenever_it_cannot_share(db: Db) {
    use axum::{routing::post, Router};
    use distributed::gateway::{
        delivery::{FlightLimits, SnapshotLimits},
        native::*,
        *,
    };
    use distributed::graphql::delivery::GatewayVersionStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tower::ServiceExt;
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let store = GatewayVersionStore::install(
        &fixture.repository.graphql_pool(),
        "fallback-test",
        ["causal_query_views".into()],
    )
    .await
    .unwrap();
    let engine = Arc::new(
        GraphqlEngine::builder(fixture.repository.pool())
            .identity(IdentityConfig::dev_headers())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["user"])
            .anonymous_role("user")
            .subscriptions(false)
            .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
            .client_projectors([projector()])
            .gateway_versions(store.clone())
            .build()
            .unwrap(),
    );
    let document = "query Alone { causal_query_views { title } }";
    let identity = engine
        .delivery_identity(&user_session(), &Request::new(document))
        .unwrap();
    // Result executions wait on this gate only while the test holds it.
    let gate = Arc::new(tokio::sync::Semaphore::new(1000));
    // An origin that admits a request without checking its client context:
    // the gateway, not the origin, then sees the context does not bind.
    let lenient = Arc::new(AtomicBool::new(false));
    let origin = {
        let gate = gate.clone();
        let lenient = lenient.clone();
        Router::new().route(
            "/graphql",
            post(move |axum::Json(mut value): axum::Json<Value>| {
                let engine = engine.clone();
                let gate = gate.clone();
                let lenient = lenient.clone();
                async move {
                    let action = value["extensions"]["gatewayDelivery"]["action"].clone();
                    if action == "snapshot" {
                        gate.acquire().await.unwrap().forget();
                    }
                    if action == "validate" && lenient.load(Ordering::SeqCst) {
                        value["extensions"]
                            .as_object_mut()
                            .unwrap()
                            .remove("gatewayFreshness");
                    }
                    let request = serde_json::from_value::<Request>(value).unwrap();
                    axum::Json(
                        serde_json::to_value(engine.execute(&user_session(), request).await)
                            .unwrap(),
                    )
                }
            }),
        )
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_url = format!("http://{}", listener.local_addr().unwrap());
    struct Stop(tokio::task::JoinHandle<()>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _server = Stop(tokio::spawn(async move {
        axum::serve(listener, origin).await.unwrap()
    }));
    let gateway = |delivery: Option<(Arc<NativeDelivery>, DeliveryCapabilities)>| {
        let capabilities = delivery.as_ref().map(|d| d.1).unwrap_or_default();
        let config = GatewayConfig {
            bindings: vec![Binding::new(
                "api",
                BindingKind::Graphql {
                    executor: GraphqlExecutor::Remote {
                        origin: origin_url.clone(),
                    },
                    capabilities: GraphqlCapabilities {
                        queries: true,
                        ..Default::default()
                    },
                    delivery: capabilities,
                    schema_extensions: vec![],
                },
            )],
            routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "api")],
        }
        .build()
        .unwrap();
        let binding = GraphqlBinding::Remote(RemoteGraphql {
            live_path: None,
            ..Default::default()
        });
        let binding = match delivery {
            Some((delivery, _)) => NativeBinding::GraphqlWithDelivery(binding, delivery),
            None => NativeBinding::Graphql(binding),
        };
        NativeGateway::new(
            config,
            patient_gateway(),
            [("api".into(), binding)],
            NativeAuth::anonymous(),
        )
        .unwrap()
        .router()
    };
    let run = |router: Router, request: Value| async move {
        let response = router
            .oneshot(
                axum::http::Request::post("/graphql")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(request.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice::<Value>(&bytes).unwrap_or_else(
                |_| json!({"unparsed": String::from_utf8_lossy(&bytes).into_owned()}),
            ),
        )
    };
    let deliveries = || {
        let snapshots = DeliveryCapabilities {
            snapshots: true,
            ..Default::default()
        };
        let coalescing = DeliveryCapabilities {
            coalescing: true,
            ..Default::default()
        };
        let both = DeliveryCapabilities {
            snapshots: true,
            coalescing: true,
            ..Default::default()
        };
        [
            (
                Arc::new(NativeDelivery::snapshots(SnapshotLimits::default()).unwrap()),
                snapshots,
            ),
            (
                Arc::new(NativeDelivery::coalescing(FlightLimits::default()).unwrap()),
                coalescing,
            ),
            (
                Arc::new(
                    NativeDelivery::new(NativeDeliveryOptions {
                        snapshots: Some(SnapshotLimits::default()),
                        coalescing: Some(FlightLimits::default()),
                        live: None,
                    })
                    .unwrap(),
                ),
                both,
            ),
        ]
    };
    let plain = json!({"query": document});
    let fresh = run(gateway(None), plain.clone()).await;
    assert_eq!(fresh.0, axum::http::StatusCode::OK);
    assert_eq!(
        fresh.1["data"]["causal_query_views"][0]["title"],
        "causal row"
    );
    for (field, value) in [
        ("schemaHash", "stale-schema"),
        ("authorizationGeneration", "stale-generation"),
        ("cacheScope", "another-subject"),
    ] {
        let mut context = json!({
            "version":1, "schemaHash":identity.schema_hash, "protocolHash":identity.protocol_hash,
            "authorizationGeneration":identity.authorization_generation,
            "cacheScope":identity.cache_scope, "pending":[], "minimum":[]
        });
        context[field] = json!(value);
        let stale = json!({"query": document, "extensions": {"gatewayFreshness": context}});
        let expected = run(gateway(None), stale.clone()).await;
        assert_eq!(expected.0, axum::http::StatusCode::OK);
        assert_eq!(
            expected.1["errors"][0]["extensions"]["code"], "FRESHNESS_SCOPE_CHANGED",
            "{field}: {}",
            expected.1
        );
        for checks in [true, false] {
            lenient.store(!checks, Ordering::SeqCst);
            for (delivery, capabilities) in deliveries() {
                assert_eq!(
                    run(gateway(Some((delivery, capabilities))), stale.clone()).await,
                    expected,
                    "stale {field} with {capabilities:?}, origin checks context: {checks}"
                );
            }
        }
        lenient.store(false, Ordering::SeqCst);
    }
    // A full registry: the one admitted consumer holds the only seat, so the
    // next identical read cannot join and must run alone, not fail.
    let full = Arc::new(
        NativeDelivery::coalescing(FlightLimits {
            groups: 1,
            consumers: 1,
            ..Default::default()
        })
        .unwrap(),
    );
    let router = gateway(Some((
        full.clone(),
        DeliveryCapabilities {
            coalescing: true,
            ..Default::default()
        },
    )));
    gate.forget_permits(gate.available_permits());
    let holder = tokio::spawn(run(router.clone(), plain.clone()));
    reaches(
        "the first consumer holds the registry's only seat",
        || full.flight_counts(),
        (1, 1),
    )
    .await;
    let alone = tokio::time::timeout(HUNG, run(router, plain.clone()))
        .await
        .expect("a consumer that cannot join runs alone instead of waiting");
    assert_eq!(alone, fresh);
    assert_eq!(full.flight_counts(), (1, 1));
    gate.add_permits(1);
    assert_eq!(holder.await.unwrap().1["data"], fresh.1["data"]);
    assert_eq!(full.flight_counts(), (0, 0));
}

/// A hundred origin subscribers to one query, with no gateway sharing in
/// front: each opens with its own read, then every change costs the origin
/// one execution, fanned out to all of them.
#[cfg(feature = "gateway")]
pub async fn hundred_origin_subscribers_share_one_execution_per_change(db: Db) {
    use distributed::graphql::delivery::GatewayVersionStore;
    let fixture = protocol_fixture_with_retention(db, 10).await;
    // The store counts result executions; it changes nothing about them.
    let versions = GatewayVersionStore::install(
        &fixture.repository.graphql_pool(),
        "live-sharing",
        ["causal_query_views".into()],
    )
    .await
    .unwrap();
    let engine = GraphqlEngine::builder(fixture.repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector()])
        .change_stream(fixture.repository.read_model_changes())
        .gateway_versions(versions.clone())
        .statement_timeout(HUNG)
        .build()
        .unwrap();
    let mut streams = (0..100)
        .map(|_| engine.execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION)))
        .collect::<Vec<_>>();
    for stream in &mut streams {
        let frame = next_wire_frame(stream).await;
        assert_live_frame(&frame, "causal_query_views", "causal row", "1", false);
    }
    let opened = versions.metrics().result_executions;
    let producers = engine.live_producer_count();
    assert_eq!(
        engine.live_subscriber_count(),
        100,
        "every stream is counted"
    );

    project_item(&fixture.repository, &fixture.bus, 2, "causal row 2").await;
    let mut first = None;
    for stream in &mut streams {
        let frame = next_wire_frame(stream).await;
        assert_live_frame(&frame, "causal_query_views", "causal row 2", "2", false);
        match &first {
            None => first = Some(frame),
            Some(first) => assert_eq!(&frame, first, "one result, fanned out"),
        }
    }
    let refreshed = versions.metrics().result_executions - opened;
    eprintln!(
        "100 origin subscribers: {producers} producers, {opened} executions to open, {refreshed} per change"
    );
    assert_eq!(producers, 1, "one shared producer");
    assert_eq!(opened, 100, "each subscriber opens with its own read");
    assert_eq!(
        refreshed, 1,
        "one execution per change, not one per subscriber"
    );

    drop(streams);
    reaches(
        "the last subscriber tears the shared producer down",
        || engine.live_producer_count(),
        0,
    )
    .await;
}

/// A task serving one address until it is dropped.
pub(crate) struct Server {
    pub origin: String,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) async fn serve(router: axum::Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    Server {
        origin,
        task: tokio::spawn(async move { axum::serve(listener, router).await.unwrap() }),
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[cfg(feature = "gateway-graphql-native")]
pub async fn hundred_subscribers_one_upstream_over_embedded_websockets(db: Db) {
    hundred_subscribers_one_upstream(db, false).await;
}

#[cfg(feature = "gateway-graphql-native")]
pub async fn hundred_subscribers_one_upstream_over_remote_websockets(db: Db) {
    hundred_subscribers_one_upstream(db, true).await;
}

#[cfg(feature = "gateway-graphql-native")]
async fn hundred_subscribers_one_upstream(db: Db, remote: bool) {
    use distributed::gateway::{delivery::LiveLimits, native::*, *};
    use distributed::graphql::{
        delivery::GatewayVersionStore, IdentityConfig, OidcConfig, WebsocketLimits,
    };
    use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
    // A fixed key: generating an RSA one takes this unoptimized build seconds
    // of CPU, and over a minute on a loaded machine.
    let encoding = EncodingKey::from_ec_pem(
        b"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgWTFfCGljY6aw3Hrt
kHmPRiazukxPLb6ilpRAewjW8nihRANCAATDskChT+Altkm9X7MI69T3IUmrQU0L
950IxEzvw/x5BMEINRMrXLBJhqzO9Bm+d6JbqA21YQmd1Kt4RzLJR1W+
-----END PRIVATE KEY-----",
    )
    .unwrap();
    let jwks = json!({"keys":[{"kty":"EC","crv":"P-256","kid":"live-test","alg":"ES256","use":"sig",
        "x":"w7JAoU_gJbZJvV-zCOvU9yFJq0FNC_edCMRM78P8eQQ","y":"wQg1EytcsEmGrM70Gb53oluoDbVhCZ3Uq3hHMslHVb4"}]})
    .to_string();
    let token = |subject: &str| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("live-test".into());
        encode(&header,&json!({"iss":"https://live-fixture.invalid","aud":"live-fixture","sub":subject,"iat":now-1,"nbf":now-1,"exp":now+3600,"roles":["user"]}),&encoding).unwrap()
    };
    async fn connect(origin: &str, token: &str, legacy: bool) -> Socket {
        let mut request = format!("{}/graphql/ws", origin.replace("http:", "ws:"))
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "sec-websocket-protocol",
            if legacy {
                "graphql-ws"
            } else {
                "graphql-transport-ws"
            }
            .parse()
            .unwrap(),
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        socket.send(WsMessage::Text(json!({"type":"connection_init","payload":{"authorization":format!("Bearer {token}")}}).to_string().into())).await.unwrap();
        let ack = tokio::time::timeout(HUNG, socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(
            matches!(ack,WsMessage::Text(ref text) if serde_json::from_str::<Value>(text).unwrap()["type"]=="connection_ack"),
            "{ack:?}"
        );
        socket
    }
    // `shown` is what a client was sent before, which only one that asked for
    // differences counts. After that it is sent those, and nobody else is.
    async fn next(socket: &mut Socket, id: &str, title: &str, shown: Option<&Value>) -> Value {
        let mut shown = shown.cloned();
        tokio::time::timeout(HUNG, async {
            loop {
                let message = socket.next().await.unwrap().unwrap();
                if let WsMessage::Text(text) = message {
                    let value: Value = serde_json::from_str(&text).unwrap();
                    if matches!(value["type"].as_str(), Some("next" | "data")) {
                        assert_eq!(value["id"], id);
                        assert!(value["payload"].get("errors").is_none(), "{value}");
                        let protocol = &value["payload"]["extensions"]["distributed"];
                        let counts = "/extensions/distributed/live/frame";
                        assert_eq!(
                            protocol.get("difference").is_some(),
                            shown
                                .as_ref()
                                .and_then(|shown| shown.pointer(counts))
                                .is_some(),
                            "{value}"
                        );
                        let frame = follow(shown.as_ref(), value["payload"].clone());
                        let frame = frame.expect("a frame that follows the last one");
                        if frame["data"]["causal_query_views"][0]["title"] == title {
                            return frame;
                        }
                        shown = Some(frame);
                    }
                }
            }
        })
        .await
        .expect("matching full live frame")
    }
    {
        eprintln!(
            "shared live transport: {}",
            if remote { "remote" } else { "embedded" }
        );
        let fixture = protocol_fixture_with_retention(db, 10).await;
        let versions = GatewayVersionStore::install(
            &fixture.repository.graphql_pool(),
            "live-fixture",
            ["causal_query_views".into()],
        )
        .await
        .unwrap();
        let oidc = OidcConfig::new("https://live-fixture.invalid", "live-fixture")
            .with_static_jwks(jwks.clone())
            .engine_roles(&["user"]);
        let engine = Arc::new(
            GraphqlEngine::builder(fixture.repository.pool())
                .service_id(SERVICE_ID)
                .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
                .roles(&["user"])
                .anonymous_role("user")
                .identity(IdentityConfig::oidc_bearer(oidc))
                .model::<CausalQueryView>(
                    ModelPermissions::new().grant("user", read().all_columns()),
                )
                .client_projectors([projector()])
                .change_stream(fixture.repository.read_model_changes())
                .gateway_versions(versions.clone())
                .statement_timeout(HUNG)
                .websocket_limits(WebsocketLimits {
                    idle_timeout: HUNG,
                    ..Default::default()
                })
                .build()
                .unwrap(),
        );
        let caps = GraphqlCapabilities {
            queries: true,
            live: true,
            ..Default::default()
        };
        let origin = serve(distributed::graphql::http::graphql_router_composed(
            engine.clone(),
            None,
            None,
        ))
        .await;
        let executor = if remote {
            GraphqlExecutor::Remote {
                origin: origin.origin.clone(),
            }
        } else {
            GraphqlExecutor::Embedded
        };
        let binding = if remote {
            GraphqlBinding::Remote(RemoteGraphql::default())
        } else {
            GraphqlBinding::Embedded(EmbeddedGraphql::new(engine.clone(), None, caps).unwrap())
        };
        let delivery = Arc::new(NativeDelivery::live(LiveLimits::default()).unwrap());
        let config = GatewayConfig {
            bindings: vec![Binding::new(
                "api",
                BindingKind::Graphql {
                    executor,
                    capabilities: caps,
                    delivery: DeliveryCapabilities {
                        live_sharing: true,
                        ..Default::default()
                    },
                    schema_extensions: vec![],
                },
            )],
            routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "api")],
        }
        .build()
        .unwrap();
        let gateway = serve(
            NativeGateway::new(
                config,
                patient_gateway(),
                [(
                    "api".into(),
                    NativeBinding::GraphqlWithDelivery(binding, delivery.clone()),
                )],
                NativeAuth::anonymous(),
            )
            .unwrap()
            .router(),
        )
        .await;
        let alice = token("alice");
        let bob = token("bob");
        let mut sockets = futures_util::future::join_all(
            (0..100).map(|_| connect(&gateway.origin, &alice, false)),
        )
        .await;
        for (n, socket) in sockets.iter_mut().enumerate() {
            let mut payload = json!({ "query": LIVE_SUBSCRIPTION });
            // Every other one asks for differences.
            if n % 2 == 0 {
                payload["extensions"] = json!({"distributed":{"differences":true}});
            }
            let subscribe =
                json!({"id":format!("consumer-{n}"),"type":"subscribe","payload":payload});
            socket
                .send(WsMessage::Text(subscribe.to_string().into()))
                .await
                .unwrap();
            // Ten at a time, as in `hundred_reads_one_execution_with_cache_disabled`.
            if n % 10 == 9 {
                reaches("consumers admitted", || delivery.live_counts().1, n + 1).await;
            }
        }
        let mut shown = Vec::new();
        for (n, socket) in sockets.iter_mut().enumerate() {
            shown.push(next(socket, &format!("consumer-{n}"), "causal row", None).await);
            assert_eq!(shown[n], shown[n % 2]);
        }
        // Only the count of its frames is for who asked alone.
        let mut first = shown[0].clone();
        let live = first["extensions"]["distributed"]["live"].as_object_mut();
        assert_eq!(live.unwrap().remove("frame"), Some(json!(1)));
        assert_eq!(first, shown[1]);
        assert_eq!(
            (delivery.live_counts().0, delivery.live_counts().1),
            (1, 100)
        );
        assert_eq!(engine.live_producer_count(), 1);
        assert_eq!(versions.metrics().validations, 100);
        assert_eq!(
            versions.metrics().result_executions,
            1,
            "100 authenticated clients should own one origin live query"
        );
        let mut bob_socket = connect(&gateway.origin, &bob, false).await;
        bob_socket
            .send(WsMessage::Text(
                json!({"id":"consumer-0","type":"subscribe","payload":{"query":LIVE_SUBSCRIPTION}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let bob_frame = next(&mut bob_socket, "consumer-0", "causal row", None).await;
        assert_ne!(
            first["extensions"]["distributed"]["cacheScope"],
            bob_frame["extensions"]["distributed"]["cacheScope"]
        );
        assert_eq!(
            (delivery.live_counts().0, engine.live_producer_count()),
            (2, 1),
            "each subject has an upstream of its own; at the origin they share the read"
        );
        bob_socket
            .send(WsMessage::Text(
                json!({"id":"consumer-0","type":"complete"})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let _ = bob_socket.close(None).await;
        project_item(&fixture.repository, &fixture.bus, 2, "committed-live").await;
        for (n, socket) in sockets.iter_mut().enumerate() {
            let id = format!("consumer-{n}");
            let frame = next(socket, &id, "committed-live", Some(&shown[n])).await;
            assert_eq!(
                frame["extensions"]["distributed"]["snapshot"]["indexes"][0]["position"],
                "2"
            );
        }
        let mut resumed = connect(&gateway.origin, &alice, true).await;
        resumed.send(WsMessage::Text(json!({"id":"legacy-resume","type":"start","payload":{"query":LIVE_SUBSCRIPTION,"extensions":{"distributed":{"resume":{"cursors":first["extensions"]["distributed"]["live"]["cursors"]}}}}}).to_string().into())).await.unwrap();
        let replay = next(&mut resumed, "legacy-resume", "committed-live", None).await;
        assert_eq!(replay["extensions"]["distributed"]["live"]["reset"], false);
        // Consumers cut off (`.3`) stay 0: losing an upstream empties the
        // registry as well, and must not pass for the last leave. The replay
        // shares its producer at the origin, but not its upstream.
        let live = || {
            let counts = delivery.live_counts();
            (counts.0, engine.live_subscriber_count(), counts.3)
        };
        reaches(
            "independent replay handed off and released its upstream",
            live,
            (1, 1, 0),
        )
        .await;
        assert!(delivery.live_counts().6 >= 1);
        for (n, socket) in sockets.iter_mut().enumerate() {
            socket
                .send(WsMessage::Text(
                    json!({"id":format!("consumer-{n}"),"type":"complete"})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            let _ = socket.close(None).await;
        }
        reaches(
            "only the resumed client is left",
            || delivery.live_counts().1,
            1,
        )
        .await;
        assert_eq!(
            engine.live_subscriber_count(),
            1,
            "remaining resumed client retains upstream ownership"
        );
        resumed
            .send(WsMessage::Text(
                json!({"id":"legacy-resume","type":"stop"})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let _ = resumed.close(None).await;
        reaches(
            "last leave tears down gateway and origin live reads",
            live,
            (0, 0, 0),
        )
        .await;
        // A stale client freshness context cannot share: it runs alone and
        // gets the origin's own answer, the one it gets with sharing off.
        let stale = json!({"query":LIVE_SUBSCRIPTION,"extensions":{"gatewayFreshness":{
            "version":1,"schemaHash":"stale","protocolHash":"stale",
            "authorizationGeneration":"stale","cacheScope":"stale","pending":[],"minimum":[]}}});
        let mut answers = Vec::new();
        for origin in [&gateway.origin, &origin.origin] {
            let mut socket = connect(origin, &alice, false).await;
            socket
                .send(WsMessage::Text(
                    json!({"id":"stale","type":"subscribe","payload":stale})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            let answer = tokio::time::timeout(HUNG, async {
                loop {
                    if let WsMessage::Text(text) = socket.next().await.unwrap().unwrap() {
                        let value: Value = serde_json::from_str(&text).unwrap();
                        if value["id"] == "stale" {
                            return value;
                        }
                    }
                }
            })
            .await
            .expect("an answer to the stale subscription");
            let _ = socket.close(None).await;
            answers.push(answer);
        }
        assert!(
            answers[1].to_string().contains("FRESHNESS_SCOPE_CHANGED"),
            "{}",
            answers[1]
        );
        assert_eq!(answers[0], answers[1]);
    }
}

#[cfg(feature = "gateway-graphql-native")]
#[tokio::test]
#[ignore = "requires pinned tests/gateway-worker npm installation and worker-build; run explicitly in Worker CI"]
async fn worker_coordinator_uses_actual_origin_projection_sql() {
    let db = Db::sqlite().await;
    use axum::{
        routing::{get, post},
        Router,
    };
    use distributed::graphql::delivery::GatewayVersionStore;
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let store = GatewayVersionStore::install(
        &fixture.repository.graphql_pool(),
        "worker-test",
        ["causal_query_views".into()],
    )
    .await
    .unwrap();
    let engine = Arc::new(
        GraphqlEngine::builder(fixture.repository.pool())
            .identity(IdentityConfig::dev_headers())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["user"])
            .anonymous_role("user")
            .subscriptions(false)
            .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
            .client_projectors([projector()])
            .gateway_versions(store.clone())
            .build()
            .unwrap(),
    );
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let handler_gate = gate.clone();
    let blocking_gate = gate.clone();
    let pool = fixture.repository.clone();
    let origin=Router::new().route("/graphql",post(move |axum::Json(value):axum::Json<Value>|{let engine=engine.clone();let gate=handler_gate.clone();async move{
        if value["extensions"]["gatewayDelivery"]["action"]=="snapshot"{gate.acquire().await.unwrap().forget();}
        axum::Json(serde_json::to_value(engine.execute(&user_session(),serde_json::from_value::<Request>(value).unwrap()).await).unwrap())
    }})).route("/__metrics",get(move ||{let store=store.clone();async move{let metrics=store.metrics();axum::Json(json!({"validations":metrics.validations,"resultExecutions":metrics.result_executions}))}}))
    .route("/__release",post(move ||{let gate=gate.clone();async move{gate.add_permits(1000);"released"}}))
    .route("/__write",post(move ||{let pool=pool.clone();async move{pool.execute("UPDATE causal_query_views SET title='external write'").await;"written"}}));
    let origin = origin.route(
        "/__block",
        post(move || {
            let gate = blocking_gate.clone();
            async move {
                gate.forget_permits(gate.available_permits());
                "blocked"
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_url = format!("http://{}", listener.local_addr().unwrap());
    struct Stop(tokio::task::JoinHandle<()>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _server = Stop(tokio::spawn(async move {
        axum::serve(listener, origin).await.unwrap()
    }));
    let result = tokio::process::Command::new("node")
        .arg("tests/gateway-worker/query-runtime.mjs")
        .env("GATEWAY_ORIGIN", origin_url)
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    println!("{}", String::from_utf8_lossy(&result.stdout));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

/// The Worker adapter counterpart of
/// `native_delivery_runs_alone_whenever_it_cannot_share`.
#[cfg(feature = "gateway-graphql-native")]
#[tokio::test]
#[ignore = "requires pinned tests/gateway-worker npm installation and worker-build; run explicitly in Worker CI"]
async fn worker_delivery_runs_alone_whenever_it_cannot_share() {
    use axum::{routing::post, Router};
    use distributed::graphql::delivery::GatewayVersionStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    let fixture = protocol_fixture_with_retention(Db::sqlite().await, 10).await;
    let store = GatewayVersionStore::install(
        &fixture.repository.graphql_pool(),
        "worker-fallback-test",
        ["causal_query_views".into()],
    )
    .await
    .unwrap();
    let engine = Arc::new(
        GraphqlEngine::builder(fixture.repository.pool())
            .identity(IdentityConfig::dev_headers())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["user"])
            .anonymous_role("user")
            .subscriptions(false)
            .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
            .client_projectors([projector()])
            .gateway_versions(store)
            .build()
            .unwrap(),
    );
    let identity = engine
        .delivery_identity(
            &user_session(),
            &Request::new("query WorkerAlone { causal_query_views { title } }"),
        )
        .unwrap();
    let context = json!({
        "version":1, "schemaHash":identity.schema_hash, "protocolHash":identity.protocol_hash,
        "authorizationGeneration":identity.authorization_generation,
        "cacheScope":identity.cache_scope, "pending":[], "minimum":[]
    });
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let lenient = Arc::new(AtomicBool::new(false));
    let (handler_gate, release_gate, block_gate) = (gate.clone(), gate.clone(), gate);
    let handler_lenient = lenient.clone();
    // Result executions wait while blocked; `/__lenient` makes validation
    // ignore the client context, as an origin that does not check it would.
    let origin = Router::new()
        .route(
            "/graphql",
            post(move |axum::Json(mut value): axum::Json<Value>| {
                let engine = engine.clone();
                let gate = handler_gate.clone();
                let lenient = handler_lenient.clone();
                async move {
                    let action = value["extensions"]["gatewayDelivery"]["action"].clone();
                    if action == "snapshot" {
                        gate.acquire().await.unwrap().forget();
                    }
                    if action == "validate" && lenient.load(Ordering::SeqCst) {
                        value["extensions"]
                            .as_object_mut()
                            .unwrap()
                            .remove("gatewayFreshness");
                    }
                    let request = serde_json::from_value::<Request>(value).unwrap();
                    axum::Json(
                        serde_json::to_value(engine.execute(&user_session(), request).await)
                            .unwrap(),
                    )
                }
            }),
        )
        .route(
            "/__release",
            post(move || {
                let gate = release_gate.clone();
                async move {
                    gate.add_permits(1000);
                    "released"
                }
            }),
        )
        .route(
            "/__block",
            post(move || {
                let gate = block_gate.clone();
                async move {
                    gate.forget_permits(gate.available_permits());
                    "blocked"
                }
            }),
        )
        .route(
            "/__lenient",
            post(move |body: String| {
                let lenient = lenient.clone();
                async move {
                    lenient.store(body == "true", Ordering::SeqCst);
                    "set"
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_url = format!("http://{}", listener.local_addr().unwrap());
    struct Stop(tokio::task::JoinHandle<()>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _server = Stop(tokio::spawn(async move {
        axum::serve(listener, origin).await.unwrap()
    }));
    let result = tokio::process::Command::new("node")
        .arg("tests/gateway-worker/fallback-runtime.mjs")
        .env("GATEWAY_ORIGIN", origin_url)
        .env("FRESHNESS_CONTEXT", context.to_string())
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    println!("{}", String::from_utf8_lossy(&result.stdout));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(feature = "gateway-graphql-native")]
#[tokio::test]
#[ignore = "requires pinned local workerd fixture; run explicitly in Worker CI"]
async fn worker_live_coordinator_uses_actual_oidc_origin() {
    let db = Db::sqlite().await;
    use axum::Router;
    use distributed::graphql::{delivery::GatewayVersionStore, IdentityConfig, OidcConfig};
    use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
    use rsa::{pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts, RsaPrivateKey, RsaPublicKey};
    let private = RsaPrivateKey::new(&mut rand::thread_rng(), 2048).unwrap();
    let public = RsaPublicKey::from(&private);
    let encoding = EncodingKey::from_rsa_pem(
        private
            .to_pkcs1_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    let jwks=json!({"keys":[{"kty":"RSA","kid":"live-test","alg":"RS256","use":"sig",
        "n":base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.n().to_bytes_be()),"e":base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.e().to_bytes_be())}]}).to_string();
    let token = |subject: &str| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("live-test".into());
        encode(&header,&json!({"iss":"https://live-fixture.invalid","aud":"live-fixture","sub":subject,"iat":now-1,"nbf":now-1,"exp":now+3600,"roles":["user"]}),&encoding).unwrap()
    };

    let fixture = protocol_fixture_with_retention(db, 5).await;
    let versions = GatewayVersionStore::install(
        &fixture.repository.graphql_pool(),
        "worker-live-fixture",
        ["causal_query_views".into()],
    )
    .await
    .unwrap();
    let oidc = OidcConfig::new("https://live-fixture.invalid", "live-fixture")
        .with_static_jwks(jwks)
        .engine_roles(&["user"]);
    let engine = Arc::new(
        GraphqlEngine::builder(fixture.repository.pool())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["user"])
            .identity(IdentityConfig::oidc_bearer(oidc))
            .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
            .client_projectors([projector()])
            .change_stream(fixture.repository.read_model_changes())
            .gateway_versions(versions.clone())
            .build()
            .unwrap(),
    );
    let router = distributed::graphql::http::graphql_router_composed(engine.clone(), None, None);
    let repository = fixture.repository.clone();
    let bus = fixture.bus.clone();
    let control=Router::new().route("/__metrics",axum::routing::get(move ||{let engine=engine.clone();let versions=versions.clone();async move{let metrics=versions.metrics();axum::Json(json!({"subscribers":engine.live_subscriber_count(),"producers":engine.live_producer_count(),"validations":metrics.validations,"resultExecutions":metrics.result_executions}))}}))
    .route("/__commit",axum::routing::post(move ||{let repository=repository.clone();let bus=bus.clone();async move{project_item(&repository,&bus,2,"worker committed").await;"committed"}}));
    let next_repository = fixture.repository.clone();
    let next_bus = fixture.bus.clone();
    let short_encoding = encoding.clone();
    let control=control.route("/__next/{position}",axum::routing::post(move |axum::extract::Path(position):axum::extract::Path<u64>|{let repository=next_repository.clone();let bus=next_bus.clone();async move{project_item(&repository,&bus,position,if position==23{"worker-22"}else{"worker update"}).await;"committed"}}))
    .route("/__short_token",axum::routing::get(move ||{let encoding=short_encoding.clone();async move{
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();let mut header=Header::new(Algorithm::RS256);header.kid=Some("live-test".into());
        axum::Json(json!({"token":encode(&header,&json!({"iss":"https://live-fixture.invalid","aud":"live-fixture","sub":"alice","iat":now-1,"nbf":now-1,"exp":now+3,"roles":["user"]}),&encoding).unwrap()}))
    }}));
    let router = router.merge(control);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_url = format!("http://{}", listener.local_addr().unwrap());
    struct Stop(tokio::task::JoinHandle<()>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _server = Stop(tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap()
    }));
    let result = tokio::process::Command::new("node")
        .arg("tests/gateway-worker/live-runtime.mjs")
        .env("GATEWAY_ORIGIN", origin_url)
        .env("GATEWAY_TOKEN_ALICE", token("alice"))
        .env("GATEWAY_TOKEN_BOB", token("bob"))
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    println!("{}", String::from_utf8_lossy(&result.stdout));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(feature = "gateway-graphql-native")]
on_each_dialect! {
    shared_reads::{
        a_shared_read_gives_everyone_tokens_of_their_own,
        a_shared_read_names_to_everyone_only_themselves,
        everyone_resumes_a_shared_read_from_their_own_cursors,
    }
    shared_reads_review::{
        the_history_one_person_resumes_from_ends_nobody_else,
        one_timeout_does_not_end_everyone_who_watches,
        cursors_of_somebody_else_are_refused_however_one_comes,
        tokens_are_equal_for_the_same_person_only,
        everyone_is_told_what_their_own_surface_shows,
        everyone_starts_over_in_another_epoch,
        everyone_is_told_of_a_new_revision_alone,
        everyone_is_answered_by_their_own_document,
        a_claim_spelled_in_another_way_is_the_same_read,
        #[ignore = "measurement: PEOPLE watch a list of ROWS rows"]
        what_a_frame_costs_a_crowd,
    }
    shared_reads_review_2::{
        tokens_are_those_of_ones_own_scope,
        whoever_takes_a_frame_in_whatever_order_gets_their_own,
    }
    tenants::{
        an_answer_kept_for_one_tenant_is_not_given_to_another,
        two_tenants_who_ask_at_once_do_not_share_the_answer,
        two_tenants_do_not_share_a_live_read_of_the_gateway,
        no_frame_or_difference_of_one_tenant_reaches_another,
        a_commit_of_one_tenant_reaches_no_live_read_of_another,
    }
    upstream::{
        a_quiet_subscriber_gets_the_next_change_embedded,
        a_quiet_subscriber_gets_the_next_change_remote,
        a_stalled_process_keeps_its_quiet_upstream,
        an_origin_that_gives_the_gateway_up_resets_every_subscriber,
        an_upstream_gone_silent_resets_every_subscriber,
        an_upstream_socket_reset_resets_every_subscriber,
        an_origin_close_frame_resets_every_subscriber,
        an_upstream_error_frame_resets_every_subscriber,
        an_upstream_that_completes_completes_every_subscriber,
        a_failed_origin_execution_resets_every_subscriber,
        an_origin_that_is_gone_resets_every_subscriber,
        a_vanished_client_releases_its_shared_read,
        clients_with_and_without_differences_share_one_upstream_embedded,
        clients_with_and_without_differences_share_one_upstream_remote,
        a_difference_names_nobody_and_what_it_makes_names_the_user_embedded,
        a_difference_names_nobody_and_what_it_makes_names_the_user_remote,
        a_client_too_slow_for_its_shared_read_recovers_with_a_complete_frame,
    }
    gateway_review::{
        every_client_holds_what_a_query_says,
        every_client_holds_what_a_query_says_when_fields_fail,
        an_answer_that_failed_for_a_moment_is_shown_again,
        a_refused_operation_says_nothing_of_the_next_one,
        what_does_not_fit_is_seen_by_nobody,
        a_slow_client_reads_what_it_was_sent_and_then_starts_again,
        a_client_that_does_not_ask_is_sent_what_the_origin_sends,
        an_id_used_again_at_once_starts_complete,
        an_upstream_that_never_fits_is_not_opened_for_ever,
        what_a_difference_says_of_itself_is_checked_as_in_a_complete_frame,
        an_upstream_opened_again_says_nothing_to_a_client_that_knows,
        an_origin_that_ends_an_expired_upstream_resets_nobody_else,
        a_read_above_the_limit_is_still_answered,
        a_finished_operation_says_nothing_to_the_next_one,
        ids_used_again_all_the_time_mix_nothing_up,
        a_frame_that_nobody_acknowledges_is_held_once,
        a_worker_holds_no_more_frames_than_it_has_room_for,
        clients_that_come_to_a_quiet_read_are_not_reset,
        an_answer_with_errors_is_handed_on,
        a_read_whose_versions_cannot_be_read_is_not_shared,
        an_origin_that_is_gone_refuses_nobody,
        a_session_has_one_scope_over_http_and_over_its_socket,
    }
    difference_review::{
        a_root_alias_keeps_its_own_record_paths,
        a_row_without_selected_fields_stays_empty,
        a_changed_row_without_selected_fields_is_followed,
        a_json_null_is_the_error_it_is_in_a_query,
        a_policy_column_of_an_embedded_model_stays_hidden,
        a_recreated_row_brings_its_new_incarnation,
        a_subscription_with_two_root_fields_is_refused,
        a_difference_brings_the_records_that_are_nowhere_shown,
    };
    projected_query_emits_exact_record_and_index_revisions_without_key_leaks,
    count_only_aggregate_emits_no_unselected_node_record_evidence,
    aggregate_node_aliases_drive_data_and_exact_record_paths,
    embedded_models_emit_index_evidence_without_record_evidence,
    query_evidence_chunks_129_unique_rows_inside_one_snapshot,
    matching_query_and_live_plans_share_snapshot_scope_not_operation_hash,
    live_subscription_accepts_an_exact_resume_without_reset,
    live_subscription_opened_before_the_first_write_receives_it_without_reset,
    live_subscription_tampering_and_wrong_scope_reset_without_errors,
    live_subscription_out_of_window_resume_resets_to_current_snapshot,
    a_frame_after_a_closed_resume_window_is_complete,
    #[cfg(feature = "gateway")]
    a_live_query_with_a_minimum_gets_differences,
    live_subscription_frames_keep_data_and_metadata_in_fifo_order,
    live_subscription_initial_failure_is_one_terminal_error_only_frame,
    live_subscription_refresh_failure_is_terminal_and_never_takes_later_metadata,
    live_subscription_replays_delete_tombstone_and_observation,
    live_subscription_emits_pathless_fence_when_a_record_leaves_the_result,
    unrestricted_live_subscription_follows_commits_outside_its_page,
    resumed_suffix_coalesces_delete_recreate_and_repeated_upserts,
    a_replay_is_told_once,
    resumes_read_together_each_replay_what_they_missed,
    roles_read_together_each_get_the_evidence_of_their_own_surface,
    multi_root_causal_query_fails_before_merging_independent_snapshots,
    row_filtered_surface_never_exposes_partition_wide_live_activity,
    http_and_graphql_ws_serialize_the_same_query_revision_envelope,
    #[cfg(feature = "gateway-graphql-native")]
    gateway_embedded_query_revision_parity,
    #[cfg(feature = "gateway-graphql-native")]
    gateway_remote_query_revision_parity,
    unowned_legacy_query_is_explicitly_incomplete_and_still_strips_keys,
    #[cfg(feature = "gateway")]
    freshness_context_binds_origin_and_rejects_unproven_minima,
    #[cfg(feature = "gateway")]
    gateway_validator_tracks_projection_commit_in_the_result_snapshot,
    #[cfg(feature = "gateway-graphql-native")]
    native_snapshot_cache_revalidates_each_consumer_without_result_sql,
    #[cfg(feature = "gateway-graphql-native")]
    hundred_reads_one_execution_with_cache_disabled,
    #[cfg(feature = "gateway-graphql-native")]
    native_delivery_runs_alone_whenever_it_cannot_share,
    #[cfg(feature = "gateway")]
    hundred_origin_subscribers_share_one_execution_per_change,
    #[cfg(feature = "gateway-graphql-native")]
    hundred_subscribers_one_upstream_over_embedded_websockets,
    #[cfg(feature = "gateway-graphql-native")]
    hundred_subscribers_one_upstream_over_remote_websockets,
}

mod difference_review;
pub(crate) mod gateway_review;
mod load;
mod shared_reads;
mod shared_reads_review;
mod shared_reads_review_2;
pub(crate) mod tenants;
mod upstream;
