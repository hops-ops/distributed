//! GraphQL queries over projected asset and pack rows.
#![cfg(feature = "graphql")]

use async_graphql::Request;
use distributed::graphql::{GraphqlEngine, IdentityConfig, ReadModels};
use distributed::microsvc::{Session, SqlStores, SqliteStores, ROLE_KEY, USER_ID_KEY};
use distributed::read_model::ReadModelWorkspaceExt;
use distributed_assets::{
    read_model_catalog, sha256_hex, AssetPackVersions, AssetTags, Assets, PackMember, APPLICATION,
    ASSET_ADMIN_ROLE, ASSET_PUBLISHER_ROLE,
};

fn read_models() -> ReadModels {
    ReadModels::new(APPLICATION)
        .model::<Assets>()
        .model::<AssetPackVersions>()
        .model::<AssetTags>()
}

fn session(role: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "alice");
    session.set(ROLE_KEY, role);
    session
}

async fn seed(stores: &SqliteStores, sha: &str) {
    let mut workspace = stores.read_models.workspace();
    workspace
        .upsert(&Assets {
            asset_id: sha.to_string(),
            sha256: sha.to_string(),
            mime_type: "image/png".into(),
            byte_size: 11,
            storage_key: format!("assets/{sha}"),
            storage_url: "memory://ok".into(),
            tags: vec!["hero".into(), "biome".into()],
            tags_csv: ",biome,hero,".into(),
            license: "CC-BY-4.0".into(),
            uploader: "alice".into(),
            verification_status: "verified".into(),
            failure_reason: String::new(),
        })
        .unwrap();
    workspace
        .upsert(&AssetPackVersions {
            pack_id: "biome-kit".into(),
            version: "1.0.0".into(),
            manifest_sha256: sha256_hex(b"manifest"),
            published_by: "alice".into(),
            member_count: 1,
            members: vec![PackMember {
                asset_id: sha.to_string(),
                sha256: sha.to_string(),
            }],
        })
        .unwrap();
    workspace
        .upsert(&AssetTags {
            tag: "hero".into(),
            asset_id: sha.to_string(),
        })
        .unwrap();
    workspace.commit().await.unwrap();
}

#[tokio::test]
async fn queries_assets_by_id_hash_tag_and_pack_version() {
    let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
    stores
        .bootstrap_read_models(&read_model_catalog())
        .await
        .unwrap();
    let sha = sha256_hex(b"hello-asset");
    seed(&stores, &sha).await;

    let engine = GraphqlEngine::builder(stores.graphql_pool())
        .service_id(APPLICATION)
        .protocol_token_key([0x51; 32])
        .roles(&[ASSET_PUBLISHER_ROLE, ASSET_ADMIN_ROLE])
        .read_models(&read_models())
        .identity(IdentityConfig::dev_headers())
        .build()
        .unwrap();

    let publisher = session(ASSET_PUBLISHER_ROLE);
    let by_id = engine
        .execute(
            &publisher,
            Request::new(format!(
                r#"{{ assets(where: {{ asset_id: {{ _eq: "{sha}" }} }}) {{ asset_id mime_type verification_status }} }}"#
            )),
        )
        .await;
    let by_id = serde_json::to_value(&by_id).unwrap();
    assert_eq!(by_id["data"]["assets"][0]["asset_id"], sha, "{by_id}");

    let by_hash = engine
        .execute(
            &publisher,
            Request::new(format!(
                r#"{{ assets(where: {{ sha256: {{ _eq: "{sha}" }} }}) {{ asset_id }} }}"#
            )),
        )
        .await;
    let by_hash = serde_json::to_value(&by_hash).unwrap();
    assert_eq!(by_hash["data"]["assets"][0]["asset_id"], sha, "{by_hash}");

    let by_tag = engine
        .execute(
            &publisher,
            Request::new(
                r#"{ assets(where: { tags_csv: { _icontains: ",hero," } }) { asset_id } }"#,
            ),
        )
        .await;
    let by_tag = serde_json::to_value(&by_tag).unwrap();
    assert_eq!(by_tag["data"]["assets"][0]["asset_id"], sha, "{by_tag}");

    let by_tag_row = engine
        .execute(
            &publisher,
            Request::new(r#"{ asset_tags(where: { tag: { _eq: "hero" } }) { tag asset_id } }"#),
        )
        .await;
    let by_tag_row = serde_json::to_value(&by_tag_row).unwrap();
    assert_eq!(
        by_tag_row["data"]["asset_tags"][0]["asset_id"], sha,
        "{by_tag_row}"
    );

    let by_pack = engine
        .execute(
            &publisher,
            Request::new(
                r#"{ asset_pack_versions(where: { pack_id: { _eq: "biome-kit" }, version: { _eq: "1.0.0" } }) { pack_id version member_count } }"#,
            ),
        )
        .await;
    let by_pack = serde_json::to_value(&by_pack).unwrap();
    assert_eq!(
        by_pack["data"]["asset_pack_versions"][0]["version"], "1.0.0",
        "{by_pack}"
    );

    let stranger = session("user");
    let denied = engine
        .execute(&stranger, Request::new("{ assets { asset_id } }"))
        .await;
    let denied = serde_json::to_value(&denied).unwrap();
    assert!(
        denied["data"]["assets"].is_null() || denied["errors"].as_array().is_some(),
        "{denied}"
    );
}
