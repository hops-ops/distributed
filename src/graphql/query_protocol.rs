//! Compiler-owned projection topology used to attach safe query/live evidence.
//!
//! This module never derives a projector partition from returned values. A
//! record key may recover its unique durable scope through Task 15 metadata,
//! while resumable index scopes are limited to Unit/Constant projectors whose
//! partition exists even for an empty query result.

use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(any(feature = "sqlite", feature = "postgres"))]
use sqlx::{Encode, Executor, IntoArguments, Type};

use super::compile::{ExtractedQueryEvidence, QueryResponsePathSegment, SqlPlan};
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use super::execute::ProtocolRead;
use super::protocol::{
    DistributedIndexRevision, DistributedLiveMetadata, DistributedLiveMode,
    DistributedProjectionObservation, DistributedQuerySnapshot, DistributedRecordRevision,
    LivePositions, OpaqueProtocolToken, ProtocolAccumulatorError, ProtocolResponseAccumulator,
    RequestedLiveResume, MAX_LIVE_RESUME_CURSORS,
};
use super::surface::{Surface, SurfaceProjectionOwner, SurfaceRowPolicy};
use crate::projection::placement::ProjectionBindingState;
use crate::projection_protocol::{
    CompiledProjectionTopology, PartitionId, ProjectionChange, ProjectionChangeCursor,
    ProjectionChangeKind, ProjectionChangeRead, ProjectionLiveRecordBatchRequest,
    ProjectionLiveRecordRequest, ProjectionObservationKind, ProjectionPartitionSnapshot,
    ProjectionPartitionSpec, ProjectionProtocolError, ProjectionRecordMetadata,
    ProjectionRecordScope, ProjectionScopeCodec, ProjectorTopologyId, RecordRevision,
};
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use crate::sqlx_repo::projection_protocol::{
    read_projection_changes_in_executor, read_projection_live_record_batch_in_executor,
    read_projection_partition_snapshot_in_executor,
};
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use crate::sqlx_repo::repo::SqlxRepoBackend;

#[derive(Clone, Debug)]
pub(crate) struct QueryProjectorRuntime {
    pub(crate) name: String,
    pub(crate) codec: Arc<ProjectionScopeCodec>,
    pub(crate) static_partition: Option<PartitionId>,
    models: BTreeSet<String>,
    dependencies: BTreeSet<String>,
    /// Public causal-observation identity for each output model. Modeled
    /// projections use their versioned program ID; legacy projections retain
    /// the physical owner name as their public identity.
    public_projection_by_model: BTreeMap<String, String>,
    /// Modeled changes must carry their authoring identity on the durable
    /// change row. Legacy rows may derive the historical physical identity.
    requires_semantic_identity: bool,
}

impl QueryProjectorRuntime {
    pub(crate) fn supports_resume(&self) -> bool {
        self.static_partition.is_some()
    }

    /// The one partition of a projector that an index plan names.
    fn partition(&self) -> &PartitionId {
        let partition = self.static_partition.as_ref();
        partition.expect("comparable index plans retain a static partition")
    }

    pub(crate) fn public_projection_for_model(&self, model: &str) -> Option<&str> {
        self.public_projection_by_model
            .get(model)
            .map(String::as_str)
    }

    /// A partition-wide change cursor is safe to expose only when every model
    /// sharing that projector partition is visible without row filtering on
    /// this exact authorization surface. Otherwise positions, causations, and
    /// tombstones could reveal activity from denied rows or models.
    fn partition_matches_authorization(&self, surface: &Surface) -> bool {
        self.models.iter().all(|model| {
            surface
                .models
                .get(model)
                .is_some_and(|model| matches!(model.row_policy, SurfaceRowPolicy::Unrestricted))
        })
    }
}

/// Full, authorization-independent topology compiled from complete schemas.
///
/// Legacy owners derive their canonical topology here. Modeled owners instead
/// reuse the exact active binding's physical identity and register the
/// authoritative Surface schemas beneath it. Role selection only filters
/// these already-validated projector identities.
#[derive(Clone, Debug, Default)]
pub(crate) struct QueryProtocolRuntime {
    projectors: BTreeMap<String, Arc<QueryProjectorRuntime>>,
    model_owners: BTreeMap<String, Arc<QueryProjectorRuntime>>,
    table_owners: BTreeMap<String, Arc<QueryProjectorRuntime>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct QueryIndexPlan {
    pub(crate) comparable: bool,
    pub(crate) projectors: Vec<Arc<QueryProjectorRuntime>>,
}

impl QueryProtocolRuntime {
    pub(crate) fn compile(surface: &Surface) -> Result<Self, String> {
        let mut runtime = Self::default();
        for projector in &surface.projectors {
            let projection = if projector.modeled.is_empty() {
                Some(compile_legacy_query_projector(surface, projector)?)
            } else {
                compile_modeled_query_projector(surface, projector)?
            };
            if let Some(projection) = projection {
                runtime.register(surface, projection)?;
            }
        }
        Ok(runtime)
    }

    fn register(
        &mut self,
        surface: &Surface,
        projection: Arc<QueryProjectorRuntime>,
    ) -> Result<(), String> {
        for model in &projection.models {
            if let Some(existing) = self
                .model_owners
                .insert(model.clone(), Arc::clone(&projection))
            {
                return Err(format!(
                    "query protocol model `{model}` has ambiguous owners `{}` and `{}`",
                    existing.name, projection.name
                ));
            }
            let table = surface
                .models
                .get(model)
                .expect("compiled projector model exists")
                .table_name
                .clone();
            if let Some(existing) = self
                .table_owners
                .insert(table.clone(), Arc::clone(&projection))
            {
                return Err(format!(
                    "query protocol table `{table}` has ambiguous owners `{}` and `{}`",
                    existing.name, projection.name
                ));
            }
        }
        if self
            .projectors
            .insert(projection.name.clone(), Arc::clone(&projection))
            .is_some()
        {
            return Err(format!(
                "query protocol projection owner `{}` is registered more than once",
                projection.name
            ));
        }
        Ok(())
    }

    pub(crate) fn visible_model_owner(
        &self,
        role_surface: &Surface,
        model: &str,
    ) -> Option<Arc<QueryProjectorRuntime>> {
        let owner = self.model_owners.get(model)?;
        role_surface
            .projectors
            .iter()
            .any(|projector| projector.name == owner.name)
            .then(|| Arc::clone(owner))
    }

    /// Build one conservative vector over every physical dependency touched by
    /// an exact query plan. Missing, denied, dynamic, or ambiguous
    /// ownership makes the vector incomparable; no scalar maximum is invented.
    ///
    /// Tables with **zero** surface projectors are skipped rather than failing
    /// the plan. Join targets such as `auth_users` are often populated by
    /// integration handlers without a unit-resume owner; they still participate
    /// in dirty matching via `tables_touched`, but must not force
    /// snapshot-only live delivery for an otherwise resumable root model (e.g.
    /// `chat_messages` with a nested `author` selection).
    pub(crate) fn index_plan(&self, role_surface: &Surface, tables: &[String]) -> QueryIndexPlan {
        if tables.is_empty() {
            return QueryIndexPlan::default();
        }
        let visible = role_surface
            .projectors
            .iter()
            .map(|projector| projector.name.as_str())
            .collect::<BTreeSet<_>>();
        let mut selected = BTreeMap::<String, Arc<QueryProjectorRuntime>>::new();
        for table in tables {
            let candidates = self
                .projectors
                .values()
                .filter(|projector| {
                    visible.contains(projector.name.as_str())
                        && projector.dependencies.contains(table)
                })
                .cloned()
                .collect::<Vec<_>>();
            match candidates.as_slice() {
                [] => {
                    // Unowned join/lookup table — omit from the resume vector.
                    continue;
                }
                [candidate] => {
                    if !candidate.supports_resume()
                        || !candidate.partition_matches_authorization(role_surface)
                    {
                        return QueryIndexPlan {
                            comparable: false,
                            projectors: Vec::new(),
                        };
                    }
                    selected.insert(candidate.name.clone(), Arc::clone(candidate));
                }
                _ => {
                    // Ambiguous ownership — fail closed.
                    return QueryIndexPlan {
                        comparable: false,
                        projectors: Vec::new(),
                    };
                }
            }
        }
        if selected.is_empty() {
            return QueryIndexPlan {
                comparable: false,
                projectors: Vec::new(),
            };
        }
        QueryIndexPlan {
            comparable: true,
            projectors: selected.into_values().collect(),
        }
    }

    #[cfg(test)]
    pub(crate) fn topology_for_model(
        &self,
        model: &str,
    ) -> Option<&crate::projection_protocol::ProjectorTopologyId> {
        self.model_owners
            .get(model)
            .map(|owner| owner.codec.topology())
    }

    #[cfg(test)]
    pub(crate) fn model_has_static_partition(&self, model: &str) -> Option<bool> {
        self.model_owners
            .get(model)
            .map(|owner| owner.static_partition.is_some())
    }

    #[cfg(test)]
    pub(crate) fn public_projection_for_model(&self, model: &str) -> Option<&str> {
        self.model_owners
            .get(model)
            .and_then(|owner| owner.public_projection_for_model(model))
    }
}

fn compile_legacy_query_projector(
    surface: &Surface,
    projector: &SurfaceProjectionOwner,
) -> Result<Arc<QueryProjectorRuntime>, String> {
    if projector.partition.is_modeled_only() {
        return Err(format!(
            "query protocol legacy projector `{}` cannot execute a modeled-only partition contract",
            projector.name
        ));
    }
    let schemas = projector
        .models
        .iter()
        .map(|model| {
            surface
                .models
                .get(model)
                .map(|model| &model.schema)
                .ok_or_else(|| {
                    format!(
                        "query protocol projector `{}` references unknown model `{model}`",
                        projector.name
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let compiled = CompiledProjectionTopology::compile(
        &projector.name,
        &projector.facts,
        &projector.models,
        &projector.partition,
        schemas,
    )
    .map_err(|error| {
        format!(
            "query protocol projector `{}` cannot compile: {error}",
            projector.name
        )
    })?;
    let codec = compiled.codec();
    let static_partition = match &projector.partition {
        ProjectionPartitionSpec::Unit => codec.encode_partition(None).map(Some),
        ProjectionPartitionSpec::Constant { value } => {
            codec.encode_partition(Some(value)).map(Some)
        }
        ProjectionPartitionSpec::InputPath { .. } => Ok(None),
        ProjectionPartitionSpec::ModeledExpression { .. }
        | ProjectionPartitionSpec::ModeledInactive => {
            unreachable!("modeled-only partitions were rejected above")
        }
    }
    .map_err(|error| {
        format!(
            "query protocol projector `{}` has invalid static partition: {error}",
            projector.name
        )
    })?;
    Ok(Arc::new(QueryProjectorRuntime {
        name: projector.name.clone(),
        codec,
        static_partition,
        models: projector.models.iter().cloned().collect(),
        dependencies: projector.dependencies.iter().cloned().collect(),
        public_projection_by_model: projector
            .models
            .iter()
            .map(|model| (model.clone(), projector.name.clone()))
            .collect(),
        requires_semantic_identity: false,
    }))
}

fn compile_modeled_query_projector(
    surface: &Surface,
    projector: &SurfaceProjectionOwner,
) -> Result<Option<Arc<QueryProjectorRuntime>>, String> {
    let active = projector
        .modeled
        .iter()
        .filter(|modeled| modeled.state() == ProjectionBindingState::Active)
        .collect::<Vec<_>>();
    let Some(first) = active.first() else {
        // Draining registrations remain on the catalog Surface so outstanding
        // work can finish, but they cannot mint new query or live evidence.
        return Ok(None);
    };
    let (first_program, first_binding) = first.raw().ok_or_else(|| {
        format!(
            "query protocol modeled owner `{}` requires the unselected catalog Surface",
            projector.name
        )
    })?;
    let first_physical = first_binding.physical_topology().ok_or_else(|| {
        format!(
            "query protocol modeled owner `{}` binding `{}` has no physical observation topology",
            projector.name,
            first.binding_id()
        )
    })?;
    let topology = ProjectorTopologyId::new(
        first_physical.version(),
        first_physical.name(),
        first_physical.digest(),
    )
    .map_err(|error| {
        format!(
            "query protocol modeled owner `{}` has invalid physical observation topology: {error}",
            projector.name
        )
    })?;
    validate_modeled_partition_binding(projector, first_program, first_binding)?;

    let mut models = BTreeSet::new();
    let mut public_projection_by_model = BTreeMap::new();
    for modeled in &active {
        let (program, binding) = modeled.raw().ok_or_else(|| {
            format!(
                "query protocol modeled owner `{}` requires the unselected catalog Surface",
                projector.name
            )
        })?;
        let physical = binding.physical_topology().ok_or_else(|| {
            format!(
                "query protocol modeled owner `{}` binding `{}` has no physical observation topology",
                projector.name,
                modeled.binding_id()
            )
        })?;
        validate_modeled_partition_binding(projector, program, binding)?;
        if physical != first_physical {
            return Err(format!(
                "query protocol modeled owner `{}` has incompatible active physical topologies",
                projector.name
            ));
        }
        if binding.partition() != first_binding.partition()
            || program.partition() != first_program.partition()
        {
            return Err(format!(
                "query protocol modeled owner `{}` has incompatible active partition protocols",
                projector.name
            ));
        }
        for model in modeled.output_models() {
            models.insert(model.clone());
            if public_projection_by_model
                .insert(model.clone(), modeled.program_id().to_string())
                .is_some()
            {
                return Err(format!(
                    "query protocol modeled owner `{}` has ambiguous active program identity for model `{model}`",
                    projector.name
                ));
            }
        }
    }
    if models.is_empty() {
        return Err(format!(
            "query protocol modeled owner `{}` has no active output models",
            projector.name
        ));
    }

    let schemas = models
        .iter()
        .map(|model| {
            surface
                .models
                .get(model)
                .map(|model| (model.model_name.as_str(), &model.schema))
                .ok_or_else(|| {
                    format!(
                        "query protocol modeled owner `{}` references unknown active model `{model}`",
                        projector.name
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let codec = Arc::new(
        ProjectionScopeCodec::with_models(topology, schemas).map_err(|error| {
            format!(
                "query protocol modeled owner `{}` cannot register its authoritative schemas: {error}",
                projector.name
            )
        })?,
    );
    let static_partition = if matches!(
        first_program.partition(),
        crate::projection::ProjectionPartition::Unit
    ) {
        Some(codec.encode_partition(None).map_err(|error| {
            format!(
                "query protocol modeled owner `{}` has invalid unit partition: {error}",
                projector.name
            )
        })?)
    } else {
        None
    };
    let dependencies = models
        .iter()
        .map(|model| {
            surface
                .models
                .get(model)
                .expect("modeled schema registration validated the model")
                .table_name
                .clone()
        })
        .collect();

    Ok(Some(Arc::new(QueryProjectorRuntime {
        name: projector.name.clone(),
        codec,
        static_partition,
        models,
        dependencies,
        public_projection_by_model,
        requires_semantic_identity: true,
    })))
}

fn validate_modeled_partition_binding(
    projector: &SurfaceProjectionOwner,
    program: &crate::projection::ProjectionProgram,
    binding: &crate::projection::placement::ProjectionBinding,
) -> Result<(), String> {
    let expected = serde_json::to_value(program.partition()).map_err(|error| {
        format!(
            "query protocol modeled owner `{}` cannot encode its partition expression: {error}",
            projector.name
        )
    })?;
    if binding.partition().expression() != &expected {
        return Err(format!(
            "query protocol modeled owner `{}` binding `{}` partition differs from its program",
            projector.name,
            binding.id()
        ));
    }
    Ok(())
}

struct PreparedRecordProbe {
    request: ProjectionLiveRecordRequest,
    paths: Vec<Vec<String>>,
}

struct PreparedQueryEvidence {
    records_complete: bool,
    records: Vec<PreparedRecordProbe>,
    indexes: QueryIndexPlan,
}

/// Records, indexes or observations one envelope may carry; pinned for the
/// client in `tests/fixtures/protocol-envelope-v1.json`.
pub(crate) const MAX_PROTOCOL_EVIDENCE_ITEMS: usize = 4_096;

/// What the store says of one result: the revisions of its rows, where its
/// projections are and, for a live query, what happened since the positions it
/// resumed from. It is the same for everybody whose query has this result and
/// says nothing of who asks. Whoever gets it [records](Self::record) it in the
/// tokens of their own scope, which nobody of another can use.
pub(crate) struct ProtocolEvidence {
    pub(crate) records_complete: bool,
    pub(crate) records: Vec<RecordEvidence>,
    indexes_comparable: bool,
    indexes: Vec<Arc<QueryProjectorRuntime>>,
    /// Where each of `indexes` is.
    pub(crate) positions: LivePositions,
    observations: Vec<ObservationEvidence>,
    /// For a live query, how it goes on from here and whether it starts over.
    pub(crate) live: Option<(DistributedLiveMode, bool)>,
    /// In the tokens of each scope that several record it for, until the last
    /// of them has.
    issued: Mutex<HashMap<OpaqueProtocolToken, (Arc<OnceLock<Issued>>, usize)>>,
}

/// The evidence in the tokens of one scope.
type Issued =
    Result<(DistributedQuerySnapshot, Option<DistributedLiveMetadata>), ProtocolAccumulatorError>;

pub(crate) struct RecordEvidence {
    pub(crate) revision: RecordRevision,
    pub(crate) tombstone: bool,
    /// Where the result shows the record. Nowhere, when what was replayed
    /// wrote it and the result does not have it.
    pub(crate) paths: Vec<Vec<String>>,
}

impl RecordEvidence {
    fn key(&self) -> (&str, &[u8]) {
        let scope = self.revision.scope();
        (scope.model(), scope.canonical_key_bytes())
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ObservationEvidence {
    causation_id: String,
    /// Versioned semantic identity used in public causal observations.
    public_projection: String,
    /// Physical owner, which only the opaque scope token names.
    projection: String,
    kind: ProjectionObservationKind,
    scope: ProjectionRecordScope,
}

impl ProtocolEvidence {
    /// Record the evidence with the response of `accumulator`, in the tokens of
    /// whom that response is for. For the `sharers` that have the same scope,
    /// this one included, they are issued once.
    ///
    /// The scope is that of the query's snapshot: a MAC over the cache scope and
    /// the schema hash, which are all that a token says of whom it is for.
    pub(crate) fn record(
        &self,
        accumulator: &ProtocolResponseAccumulator,
        sharers: usize,
    ) -> Result<(), ProtocolAccumulatorError> {
        let scope = accumulator.query_snapshot_scope()?;
        let issued = self.issued_to(&scope, sharers);
        issued.get_or_init(|| self.issue(accumulator, scope));
        let issued = Arc::unwrap_or_clone(issued).into_inner();
        let (snapshot, live) = issued.expect("issued above")?;
        accumulator.record_query_metadata(snapshot, live)
    }

    /// Where the evidence is, or will be, in the tokens of `scope`. Kept only
    /// for others who still come for it: a frame that one of many has not taken
    /// must not hold what each of them was issued.
    fn issued_to(&self, scope: &OpaqueProtocolToken, sharers: usize) -> Arc<OnceLock<Issued>> {
        if sharers < 2 {
            return Arc::default();
        }
        let mut issued = self.issued.lock().unwrap_or_else(|e| e.into_inner());
        let (tokens, others) = issued
            .entry(scope.clone())
            .or_insert_with(|| (Arc::default(), sharers));
        *others -= 1;
        match others {
            0 => issued.remove(scope).unwrap_or_default().0,
            _ => Arc::clone(tokens),
        }
    }

    /// For how many scopes it is kept in their tokens.
    #[cfg(test)]
    pub(crate) fn scopes_kept(&self) -> usize {
        self.issued.lock().unwrap().len()
    }

    fn issue(
        &self,
        accumulator: &ProtocolResponseAccumulator,
        snapshot_scope: OpaqueProtocolToken,
    ) -> Issued {
        let mut records = Vec::with_capacity(self.records.len());
        for record in &self.records {
            let scope = record.revision.scope();
            let scope_token = accumulator.issue_record_scope(scope)?;
            let at = |path| DistributedRecordRevision {
                path,
                model: scope.model().to_string(),
                scope_token: scope_token.clone(),
                incarnation: record.revision.incarnation().to_string(),
                revision: record.revision.revision().to_string(),
                tombstone: record.tombstone,
            };
            if record.paths.is_empty() {
                records.push(at(None));
            }
            records.extend(record.paths.iter().cloned().map(Some).map(at));
        }

        let resumable = live_resume_cursor_budget_allows(self.indexes.len());
        let mut indexes = Vec::with_capacity(self.indexes.len());
        for (projector, (epoch, position)) in self.indexes.iter().zip(self.positions.iter()) {
            let (topology, partition) = (projector.codec.topology(), projector.partition());
            let resume = resumable.then(|| {
                accumulator.issue_live_resume_position(
                    &projector.name,
                    &snapshot_scope,
                    topology,
                    partition,
                    epoch.as_ref(),
                    *position,
                )
            });
            indexes.push(DistributedIndexRevision {
                projection: projector.name.clone(),
                scope_token: accumulator.issue_index_scope_parts(
                    &snapshot_scope,
                    topology,
                    partition,
                )?,
                position: position.to_string(),
                resume: resume.transpose()?,
            });
        }

        let observations = self.observations.iter().map(|observation| {
            let scope = &observation.scope;
            Ok(DistributedProjectionObservation {
                causation_id: observation.causation_id.clone(),
                projection: observation.public_projection.clone(),
                model: scope.model().to_string(),
                scope_token: accumulator.issue_projection_obligation_scope(
                    &observation.causation_id,
                    &observation.projection,
                    scope.model(),
                    observation.kind,
                    scope,
                )?,
                // The frame's own record evidence carries the row clock.
                record: None,
            })
        });
        let observations = observations.collect::<Result<_, ProtocolAccumulatorError>>()?;

        let live = self.live.map(|(mode, reset)| DistributedLiveMetadata {
            mode,
            reset,
            cursors: indexes
                .iter()
                .filter_map(|index| index.resume.clone())
                .collect(),
            frame: None,
        });
        let snapshot = DistributedQuerySnapshot {
            scope_token: snapshot_scope,
            records_complete: self.records_complete,
            indexes_comparable: self.indexes_comparable,
            records,
            indexes,
            observations,
        };
        Ok((snapshot, live))
    }
}

/// Read every record/index evidence row the results of `queries` need, inside
/// the results' own snapshot (`connection`), and assemble the evidence of each.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub(crate) async fn finish_protocol_queries<DB>(
    connection: &mut DB::Connection,
    runtime: &QueryProtocolRuntime,
    queries: Vec<(&SqlPlan, &ProtocolRead, ExtractedQueryEvidence)>,
) -> Result<Vec<ProtocolEvidence>, ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let mut prepared = Vec::with_capacity(queries.len());
    // The records of every result, each once: two results may hold one, and a
    // batch that names a record twice is refused.
    let mut requests = Vec::new();
    let mut positions = HashMap::new();
    for (plan, read, extracted) in queries {
        let evidence = prepare_query_evidence(runtime, &read.role_surface, plan, extracted)?;
        let records = evidence.records.iter().map(|record| {
            let identity = (
                record.request.topology.digest(),
                record.request.model().to_string(),
                record.request.canonical_key_hash,
            );
            *positions.entry(identity).or_insert_with(|| {
                requests.push(record.request.clone());
                requests.len() - 1
            })
        });
        let records: Vec<usize> = records.collect();
        prepared.push((read, evidence, records));
    }
    // Store evidence batches are deliberately capped at 128 to bound one SQL
    // statement. A query snapshot may carry up to 4,096 records, so read it in
    // bounded chunks inside this same database snapshot and preserve positional
    // alignment for the final wire envelope.
    let mut record_metadata = Vec::with_capacity(requests.len());
    for requests in requests.chunks(crate::projection_protocol::MAX_PROJECTION_EVIDENCE_BATCH_ITEMS)
    {
        let batch = ProjectionLiveRecordBatchRequest::new(requests.to_vec())?;
        let batch = read_projection_live_record_batch_in_executor::<DB>(connection, &batch).await?;
        record_metadata.extend(batch.records);
    }

    let mut finished = Vec::with_capacity(prepared.len());
    for (read, evidence, records) in prepared {
        let own = records.into_iter().map(|at| record_metadata[at].clone());
        let (reader, resume) = (read.accumulator.as_ref(), read.live_resume.as_ref());
        let evidence =
            finish_protocol_query::<DB>(connection, reader, resume, evidence, own.collect());
        finished.push(evidence.await?);
    }
    Ok(finished)
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn finish_protocol_query<DB>(
    connection: &mut DB::Connection,
    reader: Option<&ProtocolResponseAccumulator>,
    live_resume: Option<&RequestedLiveResume>,
    prepared: PreparedQueryEvidence,
    record_metadata: Vec<Option<ProjectionRecordMetadata>>,
) -> Result<ProtocolEvidence, ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let projectors = &prepared.indexes.projectors;
    let mut partitions = Vec::with_capacity(projectors.len());
    for projector in projectors {
        let topology = projector.codec.topology();
        partitions.push(
            read_projection_partition_snapshot_in_executor::<DB>(
                connection,
                topology,
                projector.partition(),
            )
            .await?,
        );
    }
    let positions: LivePositions = partitions
        .iter()
        .map(|partition| (partition.epoch.clone(), position(partition)))
        .collect();

    // Snapshot delivery has one contract regardless of why resumability is
    // unavailable: a safe query vector can also exceed the live cursor budget.
    let resumable = !projectors.is_empty() && live_resume_cursor_budget_allows(projectors.len());
    let (live, replayed) = match live_resume {
        None => (None, Vec::new()),
        Some(_) if !resumable => (Some((DistributedLiveMode::Snapshot, true)), Vec::new()),
        Some(requested) => {
            let shown = prepared.records.iter().map(|record| record.paths.len());
            let shown = shown.sum::<usize>();
            let replayed = match replay_from(reader, requested, projectors, &positions) {
                Some(from) => {
                    replay::<DB>(connection, projectors, &partitions, from, shown).await?
                }
                None => None,
            };
            // A reset frame is a fresh authoritative snapshot. Never attach a
            // partial or untrusted change-log suffix to data that the client
            // must merge only after discarding its previous scoped state.
            let live = (DistributedLiveMode::Resumable, replayed.is_none());
            (Some(live), replayed.unwrap_or_default())
        }
    };
    query_evidence(prepared, record_metadata, positions, live, replayed)
}

fn position(partition: &ProjectionPartitionSnapshot) -> u64 {
    let head = partition.head.as_ref();
    head.map_or(0, ProjectionChangeCursor::position)
}

fn prepare_query_evidence(
    runtime: &QueryProtocolRuntime,
    role_surface: &Surface,
    plan: &SqlPlan,
    extracted: ExtractedQueryEvidence,
) -> Result<PreparedQueryEvidence, ProjectionProtocolError> {
    let mut records_complete = extracted.complete;
    let mut records = Vec::<PreparedRecordProbe>::new();
    let mut identities = BTreeMap::<(String, String, [u8; 32], Vec<u8>), usize>::new();

    for record in extracted.records {
        let Some(owner) = runtime.visible_model_owner(role_surface, &record.model) else {
            records_complete = false;
            continue;
        };
        let key = owner
            .codec
            .row_key_from_json_columns(&record.model, &record.key_columns)
            .map_err(|error| {
                ProjectionProtocolError::InvalidBatch(format!(
                    "query evidence key for model `{}` is invalid: {error}",
                    record.model
                ))
            })?;
        let request = ProjectionLiveRecordRequest::new(&owner.codec, &record.model, key)?;
        let identity = (
            owner.name.clone(),
            record.model,
            request.canonical_key_hash,
            request.canonical_key_bytes.clone(),
        );
        let path = record
            .response_path
            .into_iter()
            .map(|segment| match segment {
                QueryResponsePathSegment::Field(field) => field,
                QueryResponsePathSegment::Index(index) => index.to_string(),
            })
            .collect::<Vec<_>>();
        match identities.get(&identity).copied() {
            Some(index) => records[index].paths.push(path),
            None => {
                identities.insert(identity, records.len());
                records.push(PreparedRecordProbe {
                    request,
                    paths: vec![path],
                });
            }
        }
    }

    let mut indexes = runtime.index_plan(role_surface, &plan.tables_touched);
    if !query_index_budget_allows(indexes.projectors.len()) {
        indexes.projectors.clear();
        indexes.comparable = false;
    }
    Ok(PreparedQueryEvidence {
        records_complete,
        records,
        indexes,
    })
}

/// Where a live query that resumes as `requested` replays each of `projectors`
/// from, now that they are at `positions`. `None`: it starts over, because a
/// cursor is missing, was not issued to the `reader` or is of another epoch.
fn replay_from(
    reader: Option<&ProtocolResponseAccumulator>,
    requested: &RequestedLiveResume,
    projectors: &[Arc<QueryProjectorRuntime>],
    positions: &LivePositions,
) -> Option<Vec<u64>> {
    match requested {
        RequestedLiveResume::Absent => Some(positions.iter().map(|(_, at)| *at).collect()),
        RequestedLiveResume::Invalid => None,
        // Position zero of a partition that did not exist is the position
        // before the first write of the epoch it is born with.
        RequestedLiveResume::Positions(last) if last.len() == positions.len() => last
            .iter()
            .zip(positions.iter())
            .map(|((epoch, at), (now, _))| {
                (epoch == now || epoch.is_none() && *at == 0).then_some(*at)
            })
            .collect(),
        RequestedLiveResume::Cursors(presented, _) if presented.len() == projectors.len() => {
            let accumulator = reader?;
            let snapshot_scope = accumulator.query_snapshot_scope().ok()?;
            let verified = projectors.iter().zip(positions.iter());
            let verified = verified.map(|(projector, (epoch, _))| {
                let mut of_projector = presented
                    .iter()
                    .filter(|cursor| cursor.projection == projector.name);
                let cursor = of_projector.next()?;
                let at = cursor.position.parse().ok()?;
                accumulator
                    .verify_live_resume_position(
                        cursor,
                        &snapshot_scope,
                        &projector.name,
                        projector.codec.topology(),
                        projector.partition(),
                        epoch.as_ref(),
                        at,
                    )
                    .ok()?;
                Some(at)
            });
            verified.collect()
        }
        RequestedLiveResume::Positions(_) | RequestedLiveResume::Cursors(..) => None,
    }
}

type Replayed = Vec<(Arc<QueryProjectorRuntime>, ProjectionChange)>;

/// What happened in `projectors` since the positions `from`, beside a result
/// that shows `shown` records. `None`: the live query starts over, because the
/// change log does not reach back so far or says more than a frame may.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn replay<DB>(
    connection: &mut DB::Connection,
    projectors: &[Arc<QueryProjectorRuntime>],
    partitions: &[ProjectionPartitionSnapshot],
    from: Vec<u64>,
    shown: usize,
) -> Result<Option<Replayed>, ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    // One position ahead of its partition resets the whole logical snapshot;
    // reading other partitions first would spend work on evidence that is
    // discarded.
    let ahead = |(from, partition): (&u64, _)| *from > position(partition);
    if from.iter().zip(partitions).any(ahead) {
        return Ok(None);
    }
    let mut replayed = Vec::new();
    for ((projector, partition), from) in projectors.iter().zip(partitions).zip(from) {
        if from == position(partition) {
            continue;
        }
        let remaining = MAX_PROTOCOL_EVIDENCE_ITEMS.saturating_sub(shown + replayed.len());
        if remaining == 0 {
            return Ok(None);
        }
        let topology = projector.codec.topology();
        let epoch = partition.epoch.clone().filter(|_| from > 0);
        let after = epoch.and_then(|epoch| {
            let partition = projector.partition().clone();
            ProjectionChangeCursor::new(topology.clone(), partition, epoch, from).ok()
        });
        // A position past zero names a change, so its epoch exists.
        if after.is_none() && from > 0 {
            return Ok(None);
        }
        let read = read_projection_changes_in_executor::<DB>(
            connection,
            topology,
            projector.partition(),
            after.as_ref(),
            remaining + 1,
        )
        .await?;
        let ProjectionChangeRead::Changes { head, changes, .. } = read else {
            return Ok(None);
        };
        let last = changes.last().map(|change| change.cursor.position());
        if head != partition.head || changes.len() > remaining || last != Some(position(partition))
        {
            return Ok(None);
        }
        replayed.extend(
            changes
                .into_iter()
                .map(|change| (Arc::clone(projector), change)),
        );
    }
    Ok(Some(replayed))
}

fn live_resume_cursor_budget_allows(projector_count: usize) -> bool {
    projector_count <= MAX_LIVE_RESUME_CURSORS
}

fn query_index_budget_allows(index_count: usize) -> bool {
    index_count <= MAX_PROTOCOL_EVIDENCE_ITEMS
}

fn query_evidence(
    prepared: PreparedQueryEvidence,
    metadata: Vec<Option<ProjectionRecordMetadata>>,
    positions: LivePositions,
    live: Option<(DistributedLiveMode, bool)>,
    replayed: Replayed,
) -> Result<ProtocolEvidence, ProjectionProtocolError> {
    let invalid = |why: &str| ProjectionProtocolError::InvalidBatch(why.into());
    if metadata.len() != prepared.records.len() {
        return Err(invalid("query evidence adapter response length mismatch"));
    }
    let (mut elsewhere, observations) = replayed_evidence(replayed)?;
    let mut records_complete = prepared.records_complete;
    let mut records = Vec::with_capacity(prepared.records.len());
    let mut room = MAX_PROTOCOL_EVIDENCE_ITEMS;
    for (probe, metadata) in prepared.records.into_iter().zip(metadata) {
        let Some(metadata) = metadata else {
            records_complete = false;
            continue;
        };
        // The row is shown, so its own evidence says what the replay does.
        if let Some(replayed) = elsewhere.remove(metadata.revision.scope()) {
            match clock(&metadata.revision).cmp(&clock(&replayed.revision)) {
                Ordering::Equal if !replayed.tombstone => {}
                Ordering::Less => {
                    return Err(invalid(
                        "current query-row evidence is older than its live suffix",
                    ))
                }
                Ordering::Equal | Ordering::Greater => {
                    return Err(invalid(
                        "live record suffix conflicts with current query-row evidence",
                    ))
                }
            }
        }
        let mut paths = probe.paths;
        records_complete &= paths.len() <= room;
        paths.truncate(room);
        room -= paths.len();
        if !paths.is_empty() {
            records.push(RecordEvidence {
                revision: metadata.revision,
                tombstone: metadata.tombstone,
                paths,
            });
        }
    }
    if elsewhere.len() > room {
        return Err(invalid(
            "live record evidence exceeded the bounded response budget",
        ));
    }
    let mut elsewhere: Vec<_> = elsewhere.into_values().collect();
    elsewhere.sort_unstable_by(|a, b| a.key().cmp(&b.key()));
    records.append(&mut elsewhere);

    // Without a vector to resume from, its members say nothing.
    let comparable =
        prepared.indexes.comparable && !matches!(live, Some((DistributedLiveMode::Snapshot, _)));
    Ok(ProtocolEvidence {
        records_complete,
        records,
        indexes_comparable: comparable,
        indexes: match comparable {
            true => prepared.indexes.projectors,
            false => Vec::new(),
        },
        positions: match comparable {
            true => positions,
            false => LivePositions::default(),
        },
        observations,
        live,
        issued: Mutex::default(),
    })
}

fn clock(revision: &RecordRevision) -> (u64, u64) {
    (revision.incarnation(), revision.revision())
}

/// The last revision of each record that `replayed` wrote, and each observation
/// once.
fn replayed_evidence(
    replayed: Replayed,
) -> Result<
    (
        HashMap<ProjectionRecordScope, RecordEvidence>,
        Vec<ObservationEvidence>,
    ),
    ProjectionProtocolError,
> {
    let invalid = |why: &str| ProjectionProtocolError::InvalidBatch(why.into());
    let mut records = HashMap::<_, RecordEvidence>::new();
    let mut observations = Vec::new();
    let mut observed = HashSet::new();
    for (projector, change) in replayed {
        let kind = match change.kind {
            ProjectionChangeKind::RecordUpsert
            | ProjectionChangeKind::RecordDelete
            | ProjectionChangeKind::RecordRecreate => ProjectionObservationKind::Record,
            ProjectionChangeKind::Observation => change
                .observation_kind
                .ok_or_else(|| invalid("live projection observation omitted its kind"))?,
            ProjectionChangeKind::Checkpoint | ProjectionChangeKind::Failure => continue,
        };
        let scope = change
            .scope
            .ok_or_else(|| invalid("live change omitted its canonical scope"))?;
        if change.kind != ProjectionChangeKind::Observation {
            let revision = change
                .revision
                .ok_or_else(|| invalid("live record change omitted its revision"))?;
            let record = RecordEvidence {
                revision,
                tombstone: change.kind == ProjectionChangeKind::RecordDelete,
                paths: Vec::new(),
            };
            match records.entry(scope.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(record);
                }
                Entry::Occupied(mut entry) => {
                    let last = entry.get_mut();
                    match clock(&record.revision).cmp(&clock(&last.revision)) {
                        Ordering::Greater => *last = record,
                        Ordering::Equal if record.tombstone != last.tombstone => {
                            return Err(invalid(
                                "one live record clock carried conflicting tombstone state",
                            ))
                        }
                        Ordering::Equal | Ordering::Less => {}
                    }
                }
            }
        }
        // Modeled identity is part of the persisted change evidence. Never
        // relabel an old/null row from the currently active program after a
        // cold restart: such a change still contributes its row's revision, but
        // no causal observation, because its authoring program is unknown.
        let public_projection = match change.program_id {
            Some(program_id) => Some(program_id.to_string()),
            None if projector.requires_semantic_identity => None,
            None => projector
                .public_projection_for_model(scope.model())
                .map(str::to_owned),
        };
        if let Some(public_projection) = public_projection {
            let observation = ObservationEvidence {
                causation_id: change.causation_id,
                public_projection,
                projection: projector.name.clone(),
                kind,
                scope,
            };
            if observed.insert(observation.clone()) {
                observations.push(observation);
            }
        }
    }
    Ok((records, observations))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphql::protocol::{
        DistributedEnvelopeV1, ProtocolTokenCodec, ProtocolTokenPurpose,
    };

    /// Two who have the same scope get the same tokens, issued once and kept
    /// until the second has them. Nobody else gets them, and what is issued to
    /// somebody who shares with nobody is not kept at all.
    #[test]
    fn evidence_is_issued_once_to_those_of_one_scope() {
        let codec = ProtocolTokenCodec::new([0x4b; 32]);
        let response = |who: &str| {
            let cache = codec.issue(ProtocolTokenPurpose::CacheScope, &who);
            let envelope = DistributedEnvelopeV1::new("schema", "auth", cache.unwrap(), None);
            let response = ProtocolResponseAccumulator::new(envelope, codec.clone());
            response.bind_query_snapshot_scope(&"query").unwrap();
            response
        };
        let evidence = query_evidence(
            PreparedQueryEvidence {
                records_complete: true,
                records: Vec::new(),
                indexes: QueryIndexPlan::default(),
            },
            Vec::new(),
            LivePositions::default(),
            None,
            Vec::new(),
        )
        .unwrap();
        let kept = || evidence.scopes_kept();
        let record = |who: &str, sharers| {
            let response = response(who);
            evidence.record(&response, sharers).unwrap();
            let own = response.query_snapshot_scope().unwrap();
            let issued = response.snapshot().unwrap().snapshot.unwrap();
            assert_eq!(issued.scope_token, own, "{who} has tokens of their own");
        };
        record("alone", 1);
        assert_eq!(kept(), 0);
        record("two tabs", 2);
        record("anonymous", 3);
        assert_eq!(kept(), 2);
        record("two tabs", 2);
        assert_eq!(kept(), 1);

        let scope = response("anonymous").query_snapshot_scope().unwrap();
        let issued = evidence.issued_to(&scope, 3);
        assert!(issued.get().is_some(), "not issued again");
        assert_eq!(kept(), 1);
        assert!(Arc::ptr_eq(&issued, &evidence.issued_to(&scope, 3)));
        assert_eq!(kept(), 0);
    }

    #[test]
    fn live_and_index_resume_budget_accepts_64_and_rejects_65() {
        assert!(live_resume_cursor_budget_allows(MAX_LIVE_RESUME_CURSORS));
        assert!(!live_resume_cursor_budget_allows(
            MAX_LIVE_RESUME_CURSORS + 1
        ));
    }

    #[test]
    fn query_index_budget_accepts_4096_and_rejects_4097() {
        assert!(query_index_budget_allows(MAX_PROTOCOL_EVIDENCE_ITEMS));
        assert!(!query_index_budget_allows(MAX_PROTOCOL_EVIDENCE_ITEMS + 1));
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn wire_snapshot_preserves_persisted_modeled_identity_and_receipt_scope() {
        use std::collections::{BTreeMap, BTreeSet};

        use crate::graphql::protocol::{ProtocolTokenCodec, ProtocolTokenPurpose};
        use crate::projection_protocol::{
            InputOrder, ProjectionChangeRead, ProjectionCommitBatch, ProjectionInputFingerprint,
            ProjectionModelOwnership, ProjectionObservationKind, ProjectionObservationRequest,
            ProjectionObservationTarget, ProjectionProtocolInspect, ProjectionProtocolStore,
            ProjectionRecordExpectation, ProjectionRecordMutation, RecordTransition,
            TrustedProjectionInput,
        };
        use crate::sqlite_repo::SqliteRepository;
        use crate::table::{
            ColumnType, ExpectedVersion, PrimaryKey, RowKey, RowValue, RowValues, RowWriteMode,
            TableColumn, TableKind, TableMutation, TableRowMutation, TableSchema,
            TableSchemaRegistry,
        };

        let topology = ProjectorTopologyId::new(1, "query-wire-modeled", [0x4a; 32]).unwrap();
        static SCHEMA: std::sync::LazyLock<TableSchema> =
            std::sync::LazyLock::new(|| TableSchema {
                model_name: "WireView".into(),
                table_name: "wire_views".into(),
                columns: vec![
                    TableColumn {
                        primary_key: true,
                        ..TableColumn::new("id", "id", ColumnType::Text)
                    },
                    TableColumn::new("title", "title", ColumnType::Text),
                ],
                primary_key: PrimaryKey::new(["id"]),
                version_column: Some(crate::table::DEFAULT_TABLE_VERSION_COLUMN.into()),
                indexes: Vec::new(),
                relationships: Vec::new(),
                kind: TableKind::ReadModel,
            });
        let schema = &*SCHEMA;
        let mut table_registry = TableSchemaRegistry::new();
        table_registry.register_schema(schema.clone()).unwrap();
        let repository = SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        repository
            .bootstrap_table_schema_for_dev(&table_registry)
            .await
            .unwrap();
        let program_id = crate::projection::ProjectionProgramId::parse(&format!(
            "pp1:sha256:{}",
            "4".repeat(64)
        ))
        .unwrap();
        let ownership = ProjectionModelOwnership::new("WireView", "wire_views")
            .unwrap()
            .with_program_id(program_id);
        repository
            .register_projection_models(&topology, std::slice::from_ref(&ownership))
            .await
            .unwrap();

        let codec = Arc::new(
            ProjectionScopeCodec::with_models(topology.clone(), [("WireView", schema)]).unwrap(),
        );
        let partition = codec.encode_partition(None).unwrap();
        let key = RowKey::new([("id", RowValue::String("wire-1".into()))]);
        let scope = codec
            .encode_row_scope_in_partition("WireView", partition.clone(), &key)
            .unwrap();
        let mut values = RowValues::new();
        values.insert("id", RowValue::String("wire-1".into()));
        values.insert("title", RowValue::String("persisted".into()));
        let mutation = TableMutation::UpsertRow(TableRowMutation {
            schema: &schema,
            key: key.clone(),
            values,
            expected_version: ExpectedVersion::Any,
            mode: RowWriteMode::Upsert,
        });
        let input = TrustedProjectionInput::mint(
            topology.clone(),
            partition.clone(),
            None,
            ProjectionInputFingerprint::of_input(b"wire-input", "wire-cause-1"),
            "wire-message-1",
            "wire-cause-1",
            crate::projection_protocol::ProjectionGeneration::initial(),
        )
        .unwrap();
        let commit = repository
            .commit_projection(ProjectionCommitBatch {
                input,
                order: InputOrder::Stream,
                ownership: vec![ownership],
                mutations: vec![ProjectionRecordMutation::new(
                    scope.clone(),
                    mutation,
                    ProjectionRecordExpectation::Missing,
                    RecordTransition::Upsert,
                )
                .unwrap()],
                observations: vec![ProjectionObservationRequest {
                    kind: ProjectionObservationKind::Record,
                    target: ProjectionObservationTarget::StagedRecord(scope.clone()),
                }],
            })
            .await
            .unwrap();
        let stored_change = match repository
            .projection_changes(&topology, &partition, None, 16)
            .await
            .unwrap()
        {
            ProjectionChangeRead::Changes { changes, .. } => changes
                .into_iter()
                .find(|change| {
                    change.kind == crate::projection_protocol::ProjectionChangeKind::RecordUpsert
                })
                .expect("stored record change"),
            other => panic!("unexpected projection change read: {other:?}"),
        };
        assert_eq!(stored_change.program_id, Some(program_id));
        assert!(commit
            .changes
            .iter()
            .any(|change| change.program_id == Some(program_id)));

        let cache_scope = ProtocolTokenCodec::new([0x4b; 32])
            .issue(ProtocolTokenPurpose::CacheScope, &("wire", "cache"))
            .unwrap();
        let token_codec = ProtocolTokenCodec::new([0x4b; 32]);
        let response = || {
            let accumulator = ProtocolResponseAccumulator::new(
                super::super::protocol::DistributedEnvelopeV1::new(
                    "sha256:wire-schema",
                    "wire-auth",
                    cache_scope.clone(),
                    None,
                ),
                token_codec.clone(),
            );
            accumulator
                .bind_query_snapshot_scope(&serde_json::json!({
                    "sql": "SELECT wire_views",
                    "tables": ["wire_views"]
                }))
                .unwrap();
            accumulator
        };
        let accumulator = response();

        let runtime = Arc::new(QueryProjectorRuntime {
            name: "wire-physical-projector".into(),
            codec: Arc::clone(&codec),
            static_partition: Some(partition.clone()),
            models: BTreeSet::from(["WireView".into()]),
            dependencies: BTreeSet::from(["wire_views".into()]),
            public_projection_by_model: BTreeMap::from([(
                "WireView".into(),
                program_id.to_string(),
            )]),
            requires_semantic_identity: true,
        });
        let snapshot_scope = accumulator.query_snapshot_scope().unwrap();
        let initial_cursor = accumulator
            .issue_live_resume_position(
                &runtime.name,
                &snapshot_scope,
                runtime.codec.topology(),
                &partition,
                Some(stored_change.cursor.epoch()),
                0,
            )
            .unwrap();
        let resume = RequestedLiveResume::Cursors(
            vec![initial_cursor],
            Arc::new(accumulator.token_scope().unwrap()),
        );
        // The query finds the row, and resumes from before it was written.
        let snapshot = async || {
            let prepared = PreparedQueryEvidence {
                records_complete: true,
                records: vec![PreparedRecordProbe {
                    request: ProjectionLiveRecordRequest::new(&codec, "WireView", key.clone())
                        .unwrap(),
                    paths: vec![vec!["wire_views".into(), "0".into()]],
                }],
                indexes: QueryIndexPlan {
                    comparable: true,
                    projectors: vec![Arc::clone(&runtime)],
                },
            };
            let record = repository.projection_record(&scope).await.unwrap();
            let mut connection = repository.pool().acquire().await.unwrap();
            let evidence = finish_protocol_query::<sqlx::Sqlite>(
                &mut *connection,
                Some(&accumulator),
                Some(&resume),
                prepared,
                vec![Some(record.expect("stored record metadata"))],
            )
            .await
            .unwrap();
            assert_eq!(evidence.live, Some((DistributedLiveMode::Resumable, false)));
            let response = response();
            evidence.record(&response, 1).unwrap();
            response.snapshot().unwrap().snapshot.unwrap()
        };
        let snapshot_with_identity = snapshot().await;
        assert_eq!(snapshot_with_identity.records.len(), 1);
        assert_eq!(
            snapshot_with_identity.observations.len(),
            1,
            "modeled proof is on the wire"
        );
        let observation = &snapshot_with_identity.observations[0];
        assert_eq!(observation.causation_id, "wire-cause-1");
        assert_eq!(observation.projection, program_id.to_string());
        assert_eq!(observation.model, "WireView");

        // A sealed command receipt uses the same physical scope material and
        // semantic public label. The opaque token must be byte-for-byte equal
        // to the live observation, while the physical owner stays private.
        let receipt_scope = accumulator
            .issue_projection_obligation_scope(
                "wire-cause-1",
                &runtime.name,
                "WireView",
                ProjectionObservationKind::Record,
                &scope,
            )
            .unwrap();
        assert_eq!(observation.scope_token, receipt_scope);

        // Nulling the durable identity models pre-migration history: the row
        // and record fence remain readable, but the wire must not relabel it
        // as the currently active semantic program.
        sqlx::query("UPDATE projection_changes SET program_id = NULL WHERE change_position = ?")
            .bind(stored_change.cursor.position() as i64)
            .execute(repository.pool())
            .await
            .unwrap();
        let legacy_change = match repository
            .projection_changes(&topology, &partition, None, 16)
            .await
            .unwrap()
        {
            ProjectionChangeRead::Changes { changes, .. } => changes
                .into_iter()
                .find(|change| {
                    change.kind == crate::projection_protocol::ProjectionChangeKind::RecordUpsert
                })
                .expect("stored legacy record change"),
            other => panic!("unexpected legacy projection change read: {other:?}"),
        };
        assert!(legacy_change.program_id.is_none());
        let legacy_snapshot = snapshot().await;
        assert_eq!(legacy_snapshot.observations, Vec::new());
        assert_eq!(legacy_snapshot.records.len(), 1);
    }
}
