//! Public pack publish that requires every member to be a verified asset.

use std::sync::Arc;

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{
    load_for_command, CausalCommandContext, CausalRouteDependencies, CommandLoad, HandlerError,
    PortableCommand, PreparedCommandHandler, Routes,
};

use crate::asset::STATUS_VERIFIED;
use crate::catalog::AssetLookup;
use crate::ids::{parse_asset_id, parse_sha256};
use crate::pack::{normalize_members, AssetPack, AssetPackState, PackMember, PublishPack, PUBLISH};
use crate::rbac::{ASSET_ADMIN_ROLE, ASSET_PUBLISHER_ROLE};

/// `asset_pack.publish`: freeze a version only after members are verified.
#[derive(Clone)]
pub struct Publish {
    catalog: Arc<dyn AssetLookup>,
}

impl Publish {
    /// Mount that looks up members in `catalog` before publishing.
    pub fn new(catalog: Arc<dyn AssetLookup>) -> Self {
        Self { catalog }
    }

    /// Command name.
    pub const COMMAND: &'static str = PUBLISH;
}

fn rejected(message: impl std::fmt::Display) -> HandlerError {
    HandlerError::Rejected(message.to_string())
}

struct PublishHandler {
    catalog: Arc<dyn AssetLookup>,
}

impl<'a> PreparedCommandHandler<'a, AssetPack, PublishPack, Succeeded<AssetPackState>>
    for PublishHandler
{
    type Future = std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<PreparedCommand<Succeeded<AssetPackState>>, HandlerError>,
                > + Send
                + 'a,
        >,
    >;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, AssetPack>,
        input: PublishPack,
    ) -> Self::Future {
        let catalog = self.catalog.clone();
        Box::pin(async move { publish_verified(ctx, input, catalog).await })
    }
}

async fn require_verified_members(
    catalog: &dyn AssetLookup,
    members: &[PackMember],
) -> Result<(), HandlerError> {
    for member in members {
        let asset_id = parse_asset_id(&member.asset_id).map_err(rejected)?;
        let sha256 = parse_sha256(&member.sha256).map_err(rejected)?;
        match catalog.get_asset(&asset_id).await.map_err(rejected)? {
            None => {
                return Err(rejected(format!(
                    "pack member {asset_id} is not registered"
                )));
            }
            Some(state) if state.verification_status != STATUS_VERIFIED => {
                return Err(rejected(format!("pack member {asset_id} is not verified")));
            }
            Some(state) if state.sha256 != sha256 || state.asset_id != asset_id => {
                return Err(rejected(format!(
                    "pack member {asset_id} does not match the registered asset"
                )));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

async fn publish_verified(
    ctx: &CausalCommandContext<'_, AssetPack>,
    input: PublishPack,
    catalog: Arc<dyn AssetLookup>,
) -> Result<PreparedCommand<Succeeded<AssetPackState>>, HandlerError> {
    let publisher = ctx.user_id()?.to_owned();
    let members = normalize_members(input.members.clone()).map_err(rejected)?;
    let mut checkout = load_for_command(ctx, CommandLoad::OrCreate(input.pack_id.clone())).await?;
    let already_published = checkout
        .aggregate()
        .version(&input.version)
        .is_some_and(|existing| existing.members == members);
    if !already_published {
        require_verified_members(catalog.as_ref(), &members).await?;
    }
    checkout
        .aggregate_mut()
        .publish(&publisher, &input.pack_id, &input.version, members)
        .map_err(rejected)?;
    let payload = AssetPackState::from_pack(checkout.aggregate());
    ctx.publish_events().commit(checkout)?.succeeded(payload)
}

impl<D> PortableCommand<D> for Publish
where
    D: CausalRouteDependencies<Aggregate = AssetPack> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let catalog = self.catalog;
        routes
            .typed_command(typed_command::<PublishPack, Succeeded<AssetPackState>>(
                PUBLISH,
            ))
            .field_name("asset_packs_publish")
            .roles([ASSET_PUBLISHER_ROLE, ASSET_ADMIN_ROLE])
            .shard_by(|input: &PublishPack| input.pack_id.clone())
            .handle(PublishHandler { catalog })
    }
}
