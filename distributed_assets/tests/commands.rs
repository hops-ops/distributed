//! Aggregate commands: register, commit, idempotency, RBAC and sha256 mismatch.

use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity};
use distributed::microsvc::{CausalDispatchError, Session, ROLE_KEY, USER_ID_KEY};
use std::sync::Arc;

use distributed_assets::{
    sha256_hex, storage_key_for, Asset, AssetPack, Commit, Fail, InMemoryObjectStore, PackMember,
    Publish, Register, ASSET_ADMIN_ROLE, ASSET_PUBLISHER_ROLE, STATUS_FAILED, STATUS_PENDING,
    STATUS_VERIFIED,
};
use serde_json::json;

fn session(user: Option<&str>, role: Option<&str>) -> Session {
    let mut session = Session::new();
    if let Some(user) = user {
        session.set(USER_ID_KEY, user);
    }
    if let Some(role) = role {
        session.set(ROLE_KEY, role);
    }
    session
}

async fn dispatch<A>(
    cell: &AggregateCell<A>,
    command: &str,
    command_id: &str,
    input: serde_json::Value,
    session: Session,
) -> Result<serde_json::Value, CausalDispatchError>
where
    A: distributed::Aggregate + Send + Sync + 'static,
{
    let identity = CellCommandIdentity::new(
        "distributed-assets",
        session.user_id().unwrap_or("anonymous"),
        command_id,
    )?;
    let result = cell
        .dispatch_idempotent(command, &identity, input, session)
        .await?;
    Ok(result.payload().clone())
}

fn asset_cell(id: &str, store: Arc<InMemoryObjectStore>) -> AggregateCell<Asset> {
    AggregateCell::<Asset>::new(id)
        .unwrap()
        .mount(Register)
        .mount(Commit::new(store))
        .mount(Fail)
}

fn pack_cell(id: &str) -> AggregateCell<AssetPack> {
    AggregateCell::<AssetPack>::new(id).unwrap().mount(Publish)
}

fn register_input(sha: &str) -> serde_json::Value {
    json!({
        "asset_id": sha,
        "sha256": sha,
        "mime_type": "image/png",
        "byte_size": 11,
        "storage_url": null,
        "tags": ["hero", "biome"],
        "license": "CC-BY-4.0"
    })
}

#[tokio::test]
async fn register_and_commit_round_trip() {
    let bytes = b"hello-asset";
    let sha = sha256_hex(bytes);
    let store = Arc::new(InMemoryObjectStore::new());
    store.put(storage_key_for(&sha), bytes.to_vec());
    let cell = asset_cell(&sha, store);
    let registered = dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000001",
        register_input(&sha),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    assert_eq!(registered["verification_status"], STATUS_PENDING);
    assert_eq!(registered["uploader"], "alice");
    assert_eq!(registered["storage_key"], storage_key_for(&sha));

    let committed = dispatch(
        &cell,
        "asset.commit",
        "0190a000-0000-7000-8000-000000000002",
        json!({
            "asset_id": sha,
            "storage_url": "memory://assets/x"
        }),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    assert_eq!(committed["verification_status"], STATUS_VERIFIED);
}

#[tokio::test]
async fn replaying_the_same_command_id_is_idempotent() {
    let sha = sha256_hex(b"hello-asset");
    let cell = asset_cell(&sha, Arc::new(InMemoryObjectStore::new()));
    let input = register_input(&sha);
    let session = session(Some("alice"), Some(ASSET_PUBLISHER_ROLE));
    let first = dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000010",
        input.clone(),
        session.clone(),
    )
    .await
    .unwrap();
    let second = dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000010",
        input,
        session,
    )
    .await
    .unwrap();
    assert_eq!(first, second);
    assert_eq!(cell.history().await.unwrap().len(), 1);
}

#[tokio::test]
async fn anonymous_and_wrong_role_are_unauthorized() {
    let sha = sha256_hex(b"hello-asset");
    let cell = asset_cell(&sha, Arc::new(InMemoryObjectStore::new()));
    let anonymous = dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000020",
        register_input(&sha),
        session(None, None),
    )
    .await;
    assert!(
        matches!(
            anonymous,
            Err(CausalDispatchError::Unauthorized | CausalDispatchError::Forbidden)
        ),
        "{anonymous:?}"
    );

    let reader = dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000021",
        register_input(&sha),
        session(Some("alice"), Some("user")),
    )
    .await;
    assert!(
        matches!(
            reader,
            Err(CausalDispatchError::Unauthorized | CausalDispatchError::Forbidden)
        ),
        "{reader:?}"
    );
}

#[tokio::test]
async fn commit_rejects_sha256_mismatch_and_marks_failed() {
    let sha = sha256_hex(b"hello-asset");
    let store = Arc::new(InMemoryObjectStore::new());
    store.put(storage_key_for(&sha), b"tampered!!!".to_vec());
    let cell = asset_cell(&sha, store);
    dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000030",
        register_input(&sha),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    let mismatch = dispatch(
        &cell,
        "asset.commit",
        "0190a000-0000-7000-8000-000000000031",
        json!({
            "asset_id": sha,
            "storage_url": null
        }),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    assert_eq!(mismatch["verification_status"], STATUS_FAILED);
    assert!(
        mismatch["failure_reason"]
            .as_str()
            .unwrap()
            .contains("sha256 mismatch"),
        "{mismatch}"
    );
    let loaded = cell.load().await.unwrap().unwrap();
    assert_eq!(loaded.verification_status(), STATUS_FAILED);
}

#[tokio::test]
async fn publisher_cannot_fail_an_asset_admin_can() {
    let sha = sha256_hex(b"hello-asset");
    let cell = asset_cell(&sha, Arc::new(InMemoryObjectStore::new()));
    dispatch(
        &cell,
        "asset.register",
        "0190a000-0000-7000-8000-000000000040",
        register_input(&sha),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    let denied = dispatch(
        &cell,
        "asset.fail",
        "0190a000-0000-7000-8000-000000000041",
        json!({ "asset_id": sha, "reason": "bad object" }),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await;
    assert!(
        matches!(
            denied,
            Err(CausalDispatchError::Unauthorized | CausalDispatchError::Forbidden)
        ),
        "{denied:?}"
    );
    dispatch(
        &cell,
        "asset.fail",
        "0190a000-0000-7000-8000-000000000042",
        json!({ "asset_id": sha, "reason": "bad object" }),
        session(Some("root"), Some(ASSET_ADMIN_ROLE)),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn pack_publish_is_idempotent_and_versions_are_immutable() {
    let a = sha256_hex(b"a");
    let b = sha256_hex(b"b");
    let cell = pack_cell("biome-kit");
    let members = json!([
        { "asset_id": a, "sha256": a },
        { "asset_id": b, "sha256": b }
    ]);
    let first = dispatch(
        &cell,
        "asset_pack.publish",
        "0190a000-0000-7000-8000-000000000050",
        json!({ "pack_id": "biome-kit", "version": "1.0.0", "members": members }),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    assert_eq!(first["version"], "1.0.0");
    dispatch(
        &cell,
        "asset_pack.publish",
        "0190a000-0000-7000-8000-000000000051",
        json!({
            "pack_id": "biome-kit",
            "version": "1.0.0",
            "members": [
                { "asset_id": b, "sha256": b },
                { "asset_id": a, "sha256": a }
            ]
        }),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await
    .unwrap();
    let conflict = dispatch(
        &cell,
        "asset_pack.publish",
        "0190a000-0000-7000-8000-000000000052",
        json!({
            "pack_id": "biome-kit",
            "version": "1.0.0",
            "members": [{ "asset_id": a, "sha256": a }]
        }),
        session(Some("alice"), Some(ASSET_PUBLISHER_ROLE)),
    )
    .await;
    assert!(
        matches!(&conflict, Err(CausalDispatchError::Rejected { message, .. }) if message.contains("immutable")),
        "{conflict:?}"
    );
}

#[tokio::test]
async fn registry_commit_verifies_object_bytes() {
    let bytes = b"hello-asset";
    let sha = sha256_hex(bytes);
    let mut asset = Asset::default();
    asset
        .register(
            "alice",
            &sha,
            &sha,
            "image/png",
            bytes.len() as u64,
            None,
            vec!["hero".into()],
            "CC-BY-4.0",
        )
        .unwrap();
    let store = InMemoryObjectStore::new();
    store.put(storage_key_for(&sha), bytes.to_vec());
    let registry = distributed_assets::AssetRegistry::new(store);
    let mut session = session(Some("alice"), Some(ASSET_PUBLISHER_ROLE));
    let state = registry
        .commit_verified(&session, &mut asset, Some("memory://ok".into()))
        .await
        .unwrap();
    assert_eq!(state.verification_status, STATUS_VERIFIED);

    let mut tampered = Asset::default();
    tampered
        .register(
            "alice",
            &sha,
            &sha,
            "image/png",
            bytes.len() as u64,
            None,
            vec!["hero".into()],
            "CC-BY-4.0",
        )
        .unwrap();
    registry
        .storage()
        .put(storage_key_for(&sha), b"nope".to_vec());
    let err = registry
        .commit_verified(&session, &mut tampered, None)
        .await
        .unwrap_err();
    assert!(err.message().contains("sha256 mismatch"), "{err}");

    session.set(ROLE_KEY, "user");
    let denied = registry
        .presign_upload_default(&session, &asset)
        .await
        .unwrap_err();
    assert_eq!(denied.kind(), distributed_assets::AssetErrorKind::Forbidden);
}

#[test]
fn generated_mounts_expose_command_names() {
    assert_eq!(Register::COMMAND, "asset.register");
    assert_eq!(Commit::COMMAND, "asset.commit");
    assert_eq!(Publish::COMMAND, "asset_pack.publish");
    let _ = PackMember {
        asset_id: "a".into(),
        sha256: "a".into(),
    };
}
