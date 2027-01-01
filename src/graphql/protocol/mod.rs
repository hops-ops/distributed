//! Versioned framework metadata carried in GraphQL response extensions.
//!
//! Domain payloads remain ordinary GraphQL data. This module owns the one
//! `extensions.distributed` wire envelope plus opaque, keyed tokens for
//! authorization and projection scopes. Tokens are comparable capabilities,
//! never client-decodable identities and never bearer credentials.

#[cfg(feature = "graphql")]
mod accumulator;
#[cfg(all(test, feature = "graphql"))]
mod envelope_fixture;
mod evidence;
#[cfg(feature = "graphql")]
mod projection_metadata;
#[cfg(all(test, feature = "graphql"))]
mod tests;
#[cfg(feature = "graphql")]
mod token;
#[cfg(feature = "graphql")]
mod types;

pub(crate) use evidence::*;

#[cfg(feature = "graphql")]
pub(crate) use accumulator::issue_projection_obligation_token;
#[cfg(feature = "graphql")]
pub use accumulator::ProtocolResponseAccumulator;
#[cfg(feature = "graphql")]
pub(crate) use accumulator::{ProtocolAccumulatorError, TokenScope};
#[cfg(feature = "graphql")]
pub(crate) use projection_metadata::{
    CommandProjectionLifecycleProofV1, CommandProjectionMetadataError, CommandProjectionMetadataV1,
    CommandProjectionObligationV1, MAX_COMMAND_PROJECTION_OBLIGATIONS,
};
#[cfg(feature = "graphql")]
pub(crate) use token::{
    ProtocolTokenCodec, ProtocolTokenError, ProtocolTokenPurpose, MAX_LIVE_RESUME_CURSORS,
};
#[cfg(feature = "graphql")]
pub(crate) use types::{
    DistributedCommandConsistency, DistributedCommandMetadata, DistributedCommandState,
    DistributedEnvelopeV1, DistributedProjectionDisposition, DistributedProjectionExpectation,
    DistributedTrustedPreset, LivePositions, RequestedLiveResume,
};
