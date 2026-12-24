//! Production adapters: event-store authority and read-model discovery.

use distributed::microsvc::{SqlStores, SqliteStores};
#[cfg(feature = "graphql")]
use distributed::read_model::ReadModelWorkspaceExt;
use distributed::AggregateRepository;
#[cfg(feature = "graphql")]
use distributed_assets::{read_model_catalog, AssetLookup, ReadModelAssetCatalog, STATUS_VERIFIED};
use distributed_assets::{sha256_hex, Asset, AssetAuthority, StoreAssetAuthority, STATUS_PENDING};

#[tokio::test]
async fn store_authority_loads_the_asset_stream() {
    let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
    let repo = AggregateRepository::<_, Asset>::new(stores.events.clone());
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
            vec!["hero".into()],
            "CC-BY-4.0",
        )
        .unwrap();
    repo.publish_events().commit(&mut asset).await.unwrap();

    let authority = StoreAssetAuthority::new(stores.clone());
    let loaded = authority.load_asset(&sha).await.unwrap().unwrap();
    assert_eq!(loaded.verification_status, STATUS_PENDING);
    let err = authority.attest_verified(&sha).await.unwrap_err();
    assert!(err.message().contains("not verified"), "{err}");

    asset
        .commit("alice", &sha, &sha, bytes.len() as u64, "memory://ok")
        .unwrap();
    repo.publish_events().commit(&mut asset).await.unwrap();
    let attestation = authority.attest_verified(&sha).await.unwrap();
    assert_eq!(attestation.asset_id, sha);
    assert_eq!(attestation.sha256, sha);
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn read_model_catalog_discovers_projected_assets() {
    let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
    stores
        .bootstrap_read_models(&read_model_catalog())
        .await
        .unwrap();
    let sha = sha256_hex(b"hello-asset");
    let mut workspace = stores.read_models.workspace();
    workspace
        .upsert(&distributed_assets::Assets {
            asset_id: sha.clone(),
            sha256: sha.clone(),
            mime_type: "image/png".into(),
            byte_size: 11,
            storage_key: format!("assets/{sha}"),
            storage_url: "memory://ok".into(),
            tags: vec!["hero".into()],
            tags_csv: ",hero,".into(),
            license: "CC-BY-4.0".into(),
            uploader: "alice".into(),
            verification_status: STATUS_VERIFIED.into(),
            failure_reason: String::new(),
        })
        .unwrap();
    workspace.commit().await.unwrap();

    let catalog = ReadModelAssetCatalog::new(stores.read_models.clone());
    let row = catalog.get_asset(&sha).await.unwrap().unwrap();
    assert_eq!(row.verification_status, STATUS_VERIFIED);
    assert!(catalog.get_asset("missing").await.unwrap().is_none());

    let authority = StoreAssetAuthority::new(stores);
    assert!(authority.load_asset(&sha).await.unwrap().is_none());
}
