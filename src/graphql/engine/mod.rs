//! GraphqlEngine builder, validation, and execute entrypoint.
#![allow(clippy::items_after_test_module)]

use std::any::TypeId;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use async_graphql::{Request, Response, ServerError};
use futures_util::stream::{self, BoxStream};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::microsvc::{Service, Session, ROLE_KEY, USER_ID_KEY};
use crate::read_model::{ReadModelChange, RelationalReadModelIncludes};
use crate::table::ReadModelCatalog;
use crate::table::{
    resolve_direct_join_keys, resolve_m2m_join_keys, RelationshipKind, TableKind, TableSchema,
};

use super::client_manifest::{
    trusted_preset_descriptors, ClientExecutionLimits, ClientManifestError, ClientSurfaceIdentity,
    ClientTrustedPresetDescriptor, DistributedClientManifest, DistributedClientSurfaceExport,
};
use super::commands::TypedCommandInventory;
use super::compile::SqlDialect;
use super::cost;
use super::filter::FilterExpr;
use super::identity::{IdentityConfig, IdentityResolver, ORG_ID_KEY};
use super::naming::{
    by_pk_field, is_valid_graphql_name, object_type_name, reserved_type_names, root_list_field,
};
use super::permissions::{read, ModelPermissions, ReadPermission};
use super::protocol::{
    DistributedEnvelopeV1, DistributedLiveCursor, DistributedTrustedPreset, OpaqueProtocolToken,
    ProtocolResponseAccumulator, ProtocolTokenCodec, ProtocolTokenPurpose, RequestedLiveResume,
    TokenScope, MAX_LIVE_RESUME_CURSORS,
};
use super::query_protocol::QueryProtocolRuntime;
use super::schema as dyn_schema;
use super::sdl::graphql_sdl_from_surface;
use super::surface::{
    build_surface, surface_for_application, surface_for_role, Surface, SurfaceDialect,
    SurfaceOptions, SurfaceProjectionOwner, SurfaceProjector, SurfaceSelection,
};
use crate::command::TypedServiceCommandBinding;
use crate::command_dispatch::VerifiedPrincipal;

const GRAPHIQL_INTROSPECTION_MAX_DEPTH_FLOOR: usize = 15;
const GRAPHIQL_INTROSPECTION_MAX_FIELDS_FLOOR: usize = 10_000;
const REQUEST_ANALYSIS_MAX_DEPTH: usize = 128;
const REQUEST_ANALYSIS_MAX_SELECTIONS: usize = 4_096;

/// The operation a request runs: the named one, else the only one.
pub(crate) fn selected_operation<'d>(
    document: &'d async_graphql::parser::types::ExecutableDocument,
    name: Option<&str>,
) -> Option<&'d async_graphql::parser::types::OperationDefinition> {
    let mut operations = document.operations.iter();
    let operation = match name {
        Some(name) => {
            operations
                .find(|(candidate, _)| candidate.map(|candidate| candidate.as_str()) == Some(name))?
                .1
        }
        None => {
            let operation = operations.next()?.1;
            if operations.next().is_some() {
                return None;
            }
            operation
        }
    };
    Some(&operation.node)
}

mod auth;
mod builder;
mod core;
mod introspection;
pub(super) mod live_resume;
mod metrics;
mod protocol;
mod public_api;
mod request;
#[cfg(any(feature = "sqlite", feature = "postgres"))]
mod transaction;
mod validation;

#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub use transaction::GraphqlTransaction;
#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub(crate) use transaction::TransactionRead;

#[cfg(all(test, any(feature = "sqlite", feature = "postgres")))]
mod composite_relationship_tests;
#[cfg(all(test, any(feature = "sqlite", feature = "postgres")))]
mod tests;

pub use core::{
    ExecutionAuthority, GraphqlBuildError, GraphqlEngine, GraphqlEngineBuilder, GraphqlPool,
    GraphqlPoolSource, WebsocketLimits,
};
pub use introspection::{graphiql_enabled_from_env, graphiql_enabled_from_env_vars};

pub(crate) use auth::{role_authorization_info, role_authorization_info_for_roles};
pub(crate) use core::{
    CatalogEntry, ClientApplicationRegistration, EngineInner, ProtocolApplicationInfo,
    ProtocolRoleInfo, ProtocolRuntime, ProtocolSurfaceInfo,
};
pub(crate) use introspection::is_pure_introspection_request;
pub(crate) use live_resume::{asks_for_differences, parse_requested_live_resume};
pub(crate) use metrics::{
    attach_protocol_response, metrics_status_for_response, protocol_internal_error_response,
    record_metrics,
};
pub(crate) use protocol::{
    has_multiple_protocol_query_roots, operation_fingerprint, protocol_multi_root_error_response,
    protocol_trusted_presets, resolve_execution_authority, resolve_protocol_preset,
    select_protocol_surface, AuthorityRefusal,
};
pub(crate) use request::{keep_field_errors, MutationRefusal};
pub(crate) use validation::validate_generated_names;

#[cfg(feature = "gateway")]
pub(crate) mod read_routing;
#[cfg(feature = "gateway")]
pub use read_routing::ReadRouting;

#[cfg(feature = "gateway")]
mod delivery;
