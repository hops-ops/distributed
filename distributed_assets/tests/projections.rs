//! Domain events project into the assets and pack-version read models.

use distributed::bus::{Bus, InMemoryBus, Message, RunOptions};
use distributed::microsvc::{Routes, Service, SqlStores, SqliteStores};
use distributed::outbox::OutboxMessage;
use distributed::read_model::ReadModelWorkspaceExt;
use distributed::table::{RowKey, RowValue};
use distributed_assets::{
    projection_mounts, read_model_catalog, sha256_hex, Asset, AssetPack, AssetPackVersions, Assets,
    PackMember, APPLICATION, ASSETS, ASSET_PACK_VERSIONS,
};

#[tokio::test]
async fn registered_and_verified_events_upsert_the_assets_row() {
    let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
    stores
        .bootstrap_read_models(&read_model_catalog())
        .await
        .unwrap();

    let bytes = b"hello-asset";
    let sha = sha256_hex(bytes);
    let mut asset = Asset::default();
    asset.set_causation_id("command-1");
    asset
        .register(
            "alice",
            &sha,
            &sha,
            "image/png",
            bytes.len() as u64,
            None,
            vec!["hero".into(), "biome".into()],
            "CC-BY-4.0",
        )
        .unwrap();
    asset
        .commit(
            "alice",
            &sha,
            &sha,
            bytes.len() as u64,
            Some("memory://ok".into()),
        )
        .unwrap();

    let bus = InMemoryBus::new();
    for occurrence in asset.pending_domain_events() {
        let message: Message = OutboxMessage::from_domain_event_occurrence(occurrence)
            .unwrap()
            .into();
        bus.publish_message(message).await.unwrap();
    }

    let mounts = projection_mounts();
    Service::new()
        .named(APPLICATION)
        .routes(
            Routes::for_aggregate::<Asset, _>(&stores).consume_projection(mounts.projector(ASSETS)),
        )
        .with_bus(bus)
        .run(RunOptions::until_idle())
        .await
        .unwrap();

    let row = stores
        .read_models
        .workspace()
        .load::<Assets>(RowKey::new([("asset_id", RowValue::String(sha.clone()))]))
        .one()
        .await
        .unwrap()
        .expect("assets row");
    assert_eq!(row.data.sha256, sha);
    assert_eq!(row.data.verification_status, "verified");
    assert_eq!(row.data.uploader, "alice");
    assert!(row.data.tags_csv.contains(",hero,"));
}

#[tokio::test]
async fn pack_publish_projects_a_version_row() {
    let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
    stores
        .bootstrap_read_models(&read_model_catalog())
        .await
        .unwrap();

    let sha = sha256_hex(b"a");
    let mut pack = AssetPack::default();
    pack.set_causation_id("command-pack");
    pack.publish(
        "alice",
        "biome-kit",
        "1.0.0",
        vec![PackMember {
            asset_id: sha.clone(),
            sha256: sha,
        }],
    )
    .unwrap();

    let bus = InMemoryBus::new();
    for occurrence in pack.pending_domain_events() {
        let message: Message = OutboxMessage::from_domain_event_occurrence(occurrence)
            .unwrap()
            .into();
        bus.publish_message(message).await.unwrap();
    }

    let mounts = projection_mounts();
    Service::new()
        .named(APPLICATION)
        .routes(
            Routes::for_aggregate::<AssetPack, _>(&stores)
                .consume_projection(mounts.projector(ASSET_PACK_VERSIONS)),
        )
        .with_bus(bus)
        .run(RunOptions::until_idle())
        .await
        .unwrap();

    let row = stores
        .read_models
        .workspace()
        .load::<AssetPackVersions>(RowKey::new([
            ("pack_id", RowValue::String("biome-kit".into())),
            ("version", RowValue::String("1.0.0".into())),
        ]))
        .one()
        .await
        .unwrap()
        .expect("pack version row");
    assert_eq!(row.data.member_count, 1);
    assert_eq!(row.data.published_by, "alice");
}
