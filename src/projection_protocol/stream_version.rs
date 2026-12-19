//! The order of a stream's occurrences, separate from broker and row
//! revisions.
//!
//! A stream is one aggregate's events, or one external producer's facts about
//! one entity. Its occurrences are ordered by `(sequence, publication
//! ordinal)`; occurrences of different streams have no order. A derived
//! occurrence stays in its parent's stream at its parent's version, so it is
//! unordered against its parent and its siblings.

use super::ProjectionProtocolError;
use crate::domain_event::DomainEventOccurrence;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One occurrence's place in its stream.
///
/// Constructed by the framework from a validated canonical occurrence, never
/// from transport headers or application-supplied timestamps. A projector
/// orders its inputs by it, and a full-state (snapshot) projection fences
/// its rows with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamVersion {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    external: bool,
    aggregate_type: String,
    aggregate_id: String,
    sequence: u64,
    publication_ordinal: u32,
    occurrence_id: String,
    occurrence_fingerprint: [u8; 32],
}

/// A position within one stream, ordered by sequence and then publication
/// ordinal. Positions of different streams are never compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamPosition {
    sequence: u64,
    publication_ordinal: u32,
}

impl StreamPosition {
    pub(crate) fn new(sequence: u64, publication_ordinal: u32) -> Self {
        Self {
            sequence,
            publication_ordinal,
        }
    }

    pub fn sequence(self) -> u64 {
        self.sequence
    }

    pub fn publication_ordinal(self) -> u32 {
        self.publication_ordinal
    }
}

impl std::fmt::Display for StreamPosition {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}", self.sequence, self.publication_ordinal)
    }
}

const STREAM_IDENTITY_DOMAIN: &[u8] = b"distributed.projection.stream.v1\0";

impl StreamVersion {
    #[cfg(any(feature = "sqlite", feature = "postgres"))]
    pub(crate) fn validate_stored(&self) -> Result<(), ProjectionProtocolError> {
        if self.sequence == 0
            || crate::bus::validate_message_name(&self.aggregate_type).is_err()
            || crate::bus::validate_stable_message_id(Some(&self.aggregate_id)).is_err()
            || crate::bus::validate_stable_message_id(Some(&self.occurrence_id)).is_err()
        {
            return Err(super::corrupt_storage(
                "invalid stored source snapshot identity",
            ));
        }
        Ok(())
    }

    /// The version of `event`. A derived occurrence carries its parent's
    /// stream and position under its own id.
    pub(crate) fn from_occurrence(
        event: &DomainEventOccurrence,
    ) -> Result<Self, ProjectionProtocolError> {
        let canonical = event
            .canonical_bytes()
            .map_err(|error| ProjectionProtocolError::InvalidBatch(error.to_string()))?;
        if let Some(source) = event.external_source() {
            let mut stream = Sha256::new();
            stream.update(b"distributed.external-source-snapshot.v1\0");
            for part in [&source.stream, &source.key] {
                stream.update((part.len() as u64).to_be_bytes());
                stream.update(part.as_bytes());
            }
            return Ok(Self {
                external: true,
                aggregate_type: source.producer.clone(),
                aggregate_id: format!("external:{}", crate::hex_lower(&stream.finalize())),
                sequence: source.position,
                publication_ordinal: 0,
                occurrence_id: event.id().into(),
                occurrence_fingerprint: Sha256::digest(canonical).into(),
            });
        }
        Ok(Self {
            external: false,
            aggregate_type: event.aggregate_type().into(),
            aggregate_id: event.aggregate_id().into(),
            sequence: event.aggregate_sequence(),
            publication_ordinal: event.publication_ordinal(),
            occurrence_id: event.id().into(),
            occurrence_fingerprint: Sha256::digest(canonical).into(),
        })
    }

    /// A version of an aggregate (or, `external`, a producer's entity)
    /// stream, for tests that need one without an occurrence.
    #[cfg(test)]
    pub(crate) fn for_test(
        external: bool,
        stream: (&str, &str),
        position: (u64, u32),
        occurrence_id: &str,
    ) -> Self {
        Self {
            external,
            aggregate_type: stream.0.into(),
            aggregate_id: stream.1.into(),
            sequence: position.0,
            publication_ordinal: position.1,
            occurrence_id: occurrence_id.into(),
            occurrence_fingerprint: Sha256::digest(occurrence_id.as_bytes()).into(),
        }
    }

    pub fn position(&self) -> StreamPosition {
        StreamPosition::new(self.sequence, self.publication_ordinal)
    }

    pub fn occurrence_id(&self) -> &str {
        &self.occurrence_id
    }

    /// The stream: an aggregate's type and id, or for an external fact its
    /// producer and an id derived from its source stream and key.
    pub(crate) fn stream(&self) -> (&str, &str) {
        (&self.aggregate_type, &self.aggregate_id)
    }

    /// Canonical bytes naming this version's stream, without its position.
    pub(crate) fn stream_bytes(&self) -> Vec<u8> {
        let mut bytes = STREAM_IDENTITY_DOMAIN.to_vec();
        bytes.push(u8::from(self.external));
        for part in [&self.aggregate_type, &self.aggregate_id] {
            bytes.extend_from_slice(&(part.len() as u64).to_be_bytes());
            bytes.extend_from_slice(part.as_bytes());
        }
        bytes
    }

    #[cfg(any(feature = "sqlite", feature = "postgres"))]
    pub(crate) fn stream_digest(&self) -> [u8; 32] {
        Sha256::digest(self.stream_bytes()).into()
    }

    /// True only when this occurrence advances the same authoritative stream.
    ///
    /// Another occurrence at the stored version does not advance it: the
    /// occurrences at one version are unordered among themselves, so for a
    /// whole-row write the first to arrive wins. One occurrence id at the
    /// stored version with other bytes is a conflict.
    pub(crate) fn advances(&self, current: &Self) -> Result<bool, ProjectionProtocolError> {
        if self.external != current.external
            || self.aggregate_type != current.aggregate_type
            || self.aggregate_id != current.aggregate_id
        {
            return Err(ProjectionProtocolError::InvalidBatch(
                "source snapshot row is owned by another aggregate stream".into(),
            ));
        }
        let incoming = (self.sequence, self.publication_ordinal);
        let stored = (current.sequence, current.publication_ordinal);
        if incoming == stored
            && self.occurrence_id == current.occurrence_id
            && self.occurrence_fingerprint != current.occurrence_fingerprint
        {
            return Err(ProjectionProtocolError::InvalidBatch(
                "source snapshot version has conflicting occurrence identities".into(),
            ));
        }
        Ok(incoming > stored)
    }
}

/// Defense at the atomic commit boundary, including non-modeled writers.
pub(crate) fn validate_snapshot_write(
    current: Option<&super::ProjectionRecordMetadata>,
    incoming: Option<&StreamVersion>,
) -> Result<(), ProjectionProtocolError> {
    match (current, incoming) {
        (Some(record), Some(incoming)) => match &record.source_snapshot {
            Some(stored) if incoming.advances(stored)? => Ok(()),
            Some(_) => Err(ProjectionProtocolError::InvalidBatch(
                "source snapshot write does not advance the stored version".into(),
            )),
            None => Err(ProjectionProtocolError::InvalidBatch(
                "source snapshot requires rebuilding an unversioned row".into(),
            )),
        },
        (Some(record), None) if record.source_snapshot.is_some() => {
            Err(ProjectionProtocolError::InvalidBatch(
                "unversioned write cannot replace a source-fenced row".into(),
            ))
        }
        _ => Ok(()),
    }
}

impl std::fmt::Display for StreamVersion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} {}/{} at {} (occurrence `{}`)",
            if self.external {
                "external"
            } else {
                "aggregate"
            },
            self.aggregate_type,
            self.aggregate_id,
            self.position(),
            self.occurrence_id
        )
    }
}
