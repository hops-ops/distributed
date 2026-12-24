//! Mob Pit content packs through `distributed_assets`: register and verify
//! each manifest, publish the versioned pack, look the assets up, and refuse
//! a rollout version whose pack is not published. Lookup reconciliation runs
//! only after the snapshot row is stored.

use std::path::PathBuf;

use game_demos::common::random_hex;
use game_demos::mobpit::assets::{
    manifest_bytes, pack_version, ContentCatalog, CLASSIC_PACK_VERSION, CONTENT_PACK_ID,
    CONTENT_TAG,
};
use mobpit_rooms::content_packs;

fn temp_db() -> PathBuf {
    std::env::temp_dir().join(format!("mobpit-assets-{}.db", random_hex(10)))
}

#[tokio::test]
async fn content_packs_are_verified_published_and_looked_up() {
    let catalog = ContentCatalog::open(&temp_db()).await.unwrap();
    catalog.publish_builtin_packs().await.unwrap();

    let packs = content_packs();
    assert_eq!(packs.len(), 3);
    for pack in &packs {
        let sha = distributed_assets::sha256_hex(&manifest_bytes(pack));
        let found = catalog.lookup(&sha).await.unwrap().expect("verified asset");
        assert_eq!(found.verification_status, "verified");
        assert!(found.tags.iter().any(|tag| tag == CONTENT_TAG));
        assert!(
            catalog.published(&pack.version).await.unwrap(),
            "pack {} / {}",
            CONTENT_PACK_ID,
            pack_version(&pack.version)
        );
    }
    assert_eq!(pack_version(""), CLASSIC_PACK_VERSION);

    let ids = catalog.content_asset_ids().await.unwrap();
    assert_eq!(ids.len(), 3);

    // A lookup before the snapshot exists must not invent membership.
    assert!(!catalog
        .reconcile_asset("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        .await
        .unwrap());
}

#[tokio::test]
async fn republishing_the_same_content_packs_is_idempotent() {
    let catalog = ContentCatalog::open(&temp_db()).await.unwrap();
    catalog.publish_builtin_packs().await.unwrap();
    catalog.publish_builtin_packs().await.unwrap();
    assert_eq!(catalog.content_asset_ids().await.unwrap().len(), 3);
    assert!(catalog.published("frostfall").await.unwrap());
    assert!(!catalog.published("not-a-pack").await.unwrap());
}

#[tokio::test]
async fn corrupt_candidate_leaves_the_published_pack_usable() {
    let catalog = ContentCatalog::open(&temp_db()).await.unwrap();
    catalog.publish_builtin_packs().await.unwrap();
    let before = catalog
        .published_manifest("frostfall")
        .await
        .unwrap()
        .expect("frostfall published");

    let candidate = br#"{"version":"nightfall","name":"Nightfall"}"#;
    catalog
        .reject_corrupt_candidate(candidate, b"not-the-manifest")
        .await
        .unwrap();

    let after = catalog
        .published_manifest("frostfall")
        .await
        .unwrap()
        .expect("frostfall still published");
    assert_eq!(before, after);
    assert!(!catalog.published("nightfall").await.unwrap());
    let sha = distributed_assets::sha256_hex(&manifest_bytes(
        &content_packs()
            .into_iter()
            .find(|pack| pack.version == "frostfall")
            .unwrap(),
    ));
    let found = catalog.lookup(&sha).await.unwrap().unwrap();
    assert_eq!(found.verification_status, "verified");
}
