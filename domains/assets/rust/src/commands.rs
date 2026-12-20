//! Public commit mounts that hash object storage before recording verification.

use std::sync::Arc;

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{
    require_loaded, CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand,
    PreparedCommandHandler, Routes,
};

use crate::asset::{Asset, AssetState, CommitAsset, ADMIN_COMMIT, COMMIT};
use crate::rbac::{ASSET_ADMIN_ROLE, ASSET_PUBLISHER_ROLE};
use crate::storage::StoragePresigner;

/// `asset.commit`: verify stored bytes, then record the aggregate transition.
#[derive(Clone)]
pub struct Commit {
    storage: Arc<dyn StoragePresigner>,
}

/// `asset.admin_commit`: same verification contract as [`Commit`].
#[derive(Clone)]
pub struct AdminCommit {
    storage: Arc<dyn StoragePresigner>,
}

impl Commit {
    /// Mount that verifies `storage` before committing.
    pub fn new(storage: Arc<dyn StoragePresigner>) -> Self {
        Self { storage }
    }

    /// Command name.
    pub const COMMAND: &'static str = COMMIT;
}

impl AdminCommit {
    /// Mount that verifies `storage` before committing.
    pub fn new(storage: Arc<dyn StoragePresigner>) -> Self {
        Self { storage }
    }

    /// Command name.
    pub const COMMAND: &'static str = ADMIN_COMMIT;
}

fn rejected(message: impl std::fmt::Display) -> HandlerError {
    HandlerError::Rejected(message.to_string())
}

struct CommitHandler {
    storage: Arc<dyn StoragePresigner>,
    admin: bool,
}

impl<'a> PreparedCommandHandler<'a, Asset, CommitAsset, Succeeded<AssetState>> for CommitHandler {
    type Future = std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<PreparedCommand<Succeeded<AssetState>>, HandlerError>,
                > + Send
                + 'a,
        >,
    >;

    fn call(&self, ctx: &'a CausalCommandContext<'a, Asset>, input: CommitAsset) -> Self::Future {
        let storage = self.storage.clone();
        let admin = self.admin;
        Box::pin(async move { verify_and_commit(ctx, input, storage, admin).await })
    }
}

async fn verify_and_commit(
    ctx: &CausalCommandContext<'_, Asset>,
    input: CommitAsset,
    storage: Arc<dyn StoragePresigner>,
    admin: bool,
) -> Result<PreparedCommand<Succeeded<AssetState>>, HandlerError> {
    let actor = ctx.user_id()?.to_owned();
    let mut checkout = require_loaded(ctx.get(&input.asset_id).await?, input.asset_id.clone())?;
    let state = checkout.aggregate().state();
    if !admin && actor != state.uploader {
        return Err(rejected("not allowed to mutate this asset"));
    }
    match storage
        .verify_sha256(&state.storage_key, &state.sha256, state.byte_size)
        .await
    {
        Ok(verified) => {
            let storage_url = storage.canonical_url(&verified.key);
            let commit = if admin {
                checkout.aggregate_mut().admin_commit(
                    &actor,
                    &state.asset_id,
                    &verified.sha256,
                    verified.byte_size,
                    &storage_url,
                )
            } else {
                checkout.aggregate_mut().commit(
                    &actor,
                    &state.asset_id,
                    &verified.sha256,
                    verified.byte_size,
                    &storage_url,
                )
            };
            commit.map_err(rejected)?;
        }
        Err(error) if error.kind() == crate::AssetErrorKind::Invalid => {
            checkout
                .aggregate_mut()
                .fail(&actor, &state.asset_id, error.message())
                .map_err(rejected)?;
        }
        Err(error) => return Err(rejected(error)),
    }
    let payload = AssetState::from_asset(checkout.aggregate());
    ctx.publish_events().commit(checkout)?.succeeded(payload)
}

impl<D> PortableCommand<D> for Commit
where
    D: CausalRouteDependencies<Aggregate = Asset> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let storage = self.storage;
        routes
            .typed_command(typed_command::<CommitAsset, Succeeded<AssetState>>(COMMIT))
            .field_name("assets_commit")
            .roles([ASSET_PUBLISHER_ROLE, ASSET_ADMIN_ROLE])
            .shard_by(|input: &CommitAsset| input.asset_id.clone())
            .handle(CommitHandler {
                storage,
                admin: false,
            })
    }
}

impl<D> PortableCommand<D> for AdminCommit
where
    D: CausalRouteDependencies<Aggregate = Asset> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let storage = self.storage;
        routes
            .typed_command(typed_command::<CommitAsset, Succeeded<AssetState>>(
                ADMIN_COMMIT,
            ))
            .field_name("assets_admin_commit")
            .roles([ASSET_ADMIN_ROLE])
            .shard_by(|input: &CommitAsset| input.asset_id.clone())
            .handle(CommitHandler {
                storage,
                admin: true,
            })
    }
}
